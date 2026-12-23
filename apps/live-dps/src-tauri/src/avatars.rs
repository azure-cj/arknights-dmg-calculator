//! Operator avatars from arknights.wiki.gg, fetched the first time an operator
//! is shown and kept in the app's data folder.
//!
//! An operator has a base avatar, an Elite 2 one, and one for each skin. The
//! page shows the first two; the screen reader needs them all, because a
//! card shows whichever the player has set.
//!
//! An empty `<id>.skins-checked` file marks an operator whose avatars were all
//! fetched. New skins keep coming out, so an operator is looked up again when
//! the mark is a week old, without anyone waiting for it. (Before skins were
//! fetched the mark was called `<id>.checked`; those operators are looked up
//! once more.)

use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use base64::Engine;
use dps_data::images::{avatars_url, is_skin_file, parse_imageinfo, parse_skins, skin_file_name};
use dps_data::ImageKind;

const USER_AGENT: &str = concat!("LiveDPS/", env!("CARGO_PKG_VERSION"), " (Arknights fan app)");

/// How long the wiki gets to take a connection, and to send one answer.
/// Without limits a wiki that doesn't answer would hold up whoever asked.
const CONNECT: Duration = Duration::from_secs(6);
const ANSWER: Duration = Duration::from_secs(25);

/// Most requests to the wiki at the same time, whoever makes them.
const AT_ONCE: usize = 6;

/// Most of one operator's pictures downloaded at the same time.
const PICTURES_AT_ONCE: usize = 3;

/// How old an operator's mark may be before new skins are looked for.
const LOOK_AGAIN: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// After the wiki failed to answer, how long it's left alone about operators
/// that already have a picture.
const REST: Duration = Duration::from_secs(30);

/// Numbers the downloads, so that two of the same picture at once don't
/// write to the same unfinished file.
static DOWNLOADS: AtomicU32 = AtomicU32::new(0);

/// The avatar to show at `elite` as a `data:` URL. Looks the operator up on the
/// wiki the first time; `None` when the wiki has no avatar for them.
pub fn data_url(folder: &Path, id: &str, name: &str, has_e2: bool, elite: u8) -> Result<Option<String>, String> {
    let base = folder.join(ImageKind::Icon.file_name(id));
    let e2 = folder.join(ImageKind::Elite2Icon.file_name(id));
    let wanted = if elite >= 2 && has_e2 { &e2 } else { &base };
    if wanted.exists() {
        // Nobody has to wait for the skins to see this one.
        if lookup_due(folder, id) != Due::No {
            look_up_behind(folder, id, name, has_e2);
        }
    } else if let Err(e) = look_up_once(folder, id, name, has_e2) {
        if !base.exists() {
            return Err(e);
        }
    }
    let path = if wanted.exists() { wanted } else { &base };
    Ok(fs::read(path).ok().map(|bytes| {
        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
    }))
}

/// Every avatar the device has for the operator, as PNG files: the base
/// art, the Elite 2 art when there is one, and every skin. The screen reader
/// knows an operator's card by them.
pub fn on_disk(folder: &Path, id: &str) -> Vec<Vec<u8>> {
    let mut skins: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|file| file.file_name().to_str().is_some_and(|name| is_skin_file(id, name)))
        .map(|file| file.path())
        .collect();
    skins.sort_unstable();
    let others = ImageKind::ALL.iter().map(|kind| folder.join(kind.file_name(id)));
    others.chain(skins).filter_map(|path| fs::read(path).ok()).collect()
}

/// Fetches the operator's avatars, skins included, unless that was done
/// before. If it was done long ago, new skins are looked for without waiting
/// for them. An error means the wiki didn't answer, or an avatar other than
/// a skin couldn't be had; those on the device can still be used.
pub fn look_up_once(folder: &Path, id: &str, name: &str, has_e2: bool) -> Result<(), String> {
    match lookup_due(folder, id) {
        Due::No => Ok(()),
        Due::Again => {
            look_up_behind(folder, id, name, has_e2);
            Ok(())
        }
        Due::First => look_up(folder, id, name, has_e2),
    }
}

/// Whether an operator has to be looked up on the wiki.
#[derive(Debug, PartialEq, Eq)]
enum Due {
    No,
    /// Looked up before, but long ago: there may be new skins.
    Again,
    /// Never looked up in full.
    First,
}

fn mark_of(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.skins-checked"))
}

fn lookup_due(folder: &Path, id: &str) -> Due {
    let Ok(marked) = fs::metadata(mark_of(folder, id)).and_then(|mark| mark.modified()) else { return Due::First };
    due_after(marked, SystemTime::now())
}

fn due_after(marked: SystemTime, now: SystemTime) -> Due {
    match now.duration_since(marked) {
        Ok(age) if age > LOOK_AGAIN => Due::Again,
        // A mark from the future means the clock was changed.
        _ => Due::No,
    }
}

/// Looks the operator up on a thread of its own. If it fails, the next one
/// to need the operator tries again.
fn look_up_behind(folder: &Path, id: &str, name: &str, has_e2: bool) {
    let (folder, id, name) = (folder.to_owned(), id.to_owned(), name.to_owned());
    let _ = thread::Builder::new().spawn(move || look_up(&folder, &id, &name, has_e2));
}

/// Looks the operator up now. If someone else is at it already, waits for
/// them instead of asking twice.
fn look_up(folder: &Path, id: &str, name: &str, has_e2: bool) -> Result<(), String> {
    let _turn = Turn::wait_for(id);
    if lookup_due(folder, id) == Due::No {
        return Ok(());
    }
    if folder.join(ImageKind::Icon.file_name(id)).exists() && wiki_rests() {
        return Err("the wiki didn't answer a moment ago".into());
    }
    if fetch(folder, id, name, has_e2)? {
        // Written anew, so that its age counts from now.
        let _ = fs::write(mark_of(folder, id), id);
    }
    Ok(())
}

/// Locks even if a thread panicked while it held the lock: nothing kept
/// under these locks can be left half changed.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The operators being looked up right now.
static LOOKING: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static LOOKED: Condvar = Condvar::new();

/// Being the only one to look an operator up, until it's dropped.
struct Turn(String);

impl Turn {
    fn wait_for(id: &str) -> Self {
        let mut looking = lock(&LOOKING);
        while !looking.get_or_insert_with(HashSet::new).insert(id.to_owned()) {
            looking = LOOKED.wait(looking).unwrap_or_else(PoisonError::into_inner);
        }
        Self(id.to_owned())
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if let Some(looking) = lock(&LOOKING).as_mut() {
            looking.remove(&self.0);
        }
        LOOKED.notify_all();
    }
}

/// How many requests to the wiki are under way.
static ASKING: Mutex<usize> = Mutex::new(0);
static ANSWERED: Condvar = Condvar::new();

/// Room for one request, until it's dropped.
struct Slot;

impl Slot {
    fn wait() -> Self {
        let mut asking = lock(&ASKING);
        while *asking >= AT_ONCE {
            asking = ANSWERED.wait(asking).unwrap_or_else(PoisonError::into_inner);
        }
        *asking += 1;
        Self
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        *lock(&ASKING) -= 1;
        ANSWERED.notify_one();
    }
}

/// When the wiki last failed to answer.
static FAILED: Mutex<Option<Instant>> = Mutex::new(None);

fn wiki_rests() -> bool {
    lock(&FAILED).is_some_and(|at| at.elapsed() < REST)
}

/// Asks the wiki for one address and hands the answer to `read`.
fn ask<T>(
    wiki: &ureq::Agent,
    url: &str,
    read: impl FnOnce(ureq::Response) -> io::Result<T>,
) -> Result<T, String> {
    let _slot = Slot::wait();
    // It may have failed for the ones before while this one waited.
    if wiki_rests() {
        return Err("the wiki didn't answer a moment ago".into());
    }
    let answer = wiki.get(url).set("User-Agent", USER_AGENT).call();
    // "No such file" is an answer too.
    if matches!(answer, Err(ureq::Error::Transport(_))) {
        *lock(&FAILED) = Some(Instant::now());
    }
    // So is one that stops halfway.
    read(answer.map_err(|e| e.to_string())?).map_err(|e| {
        *lock(&FAILED) = Some(Instant::now());
        e.to_string()
    })
}

/// One avatar to download.
struct Wanted {
    file: String,
    url: String,
    skin: bool,
}

/// Downloads the avatars that aren't on the device yet. Returns whether the
/// operator is complete: a skin that couldn't be downloaded is left for the
/// next time, and only a failing base or Elite 2 avatar is an error.
fn fetch(folder: &Path, id: &str, name: &str, has_e2: bool) -> Result<bool, String> {
    fs::create_dir_all(folder).map_err(|e| format!("can't create {}: {e}", folder.display()))?;
    let kinds: &[ImageKind] = if has_e2 { &ImageKind::ALL } else { &[ImageKind::Icon] };
    let titles: Vec<String> = kinds.iter().map(|k| k.wiki_title(name)).collect();
    let wiki = ureq::AgentBuilder::new().timeout_connect(CONNECT).timeout(ANSWER).build();
    let body = ask(&wiki, &avatars_url(name, &titles), |answer| answer.into_string())
        .map_err(|e| format!("asking the wiki: {e}"))?;
    let mut urls = parse_imageinfo(&body).map_err(|e| format!("reading the wiki's answer: {e}"))?;
    let skins = parse_skins(&body, name).map_err(|e| format!("reading the wiki's answer: {e}"))?;

    let mut wanted: Vec<Wanted> = kinds
        .iter()
        .zip(&titles)
        .filter_map(|(kind, title)| Some(Wanted { file: kind.file_name(id), url: urls.remove(title)??, skin: false }))
        .collect();
    wanted.extend(skins.into_iter().map(|s| Wanted { file: skin_file_name(id, &s.skin), url: s.url, skin: true }));
    wanted.retain(|w| !folder.join(&w.file).exists());
    download_all(&wanted, |w| download(&wiki, &w.url, &folder.join(&w.file)))
}

/// Downloads a few at a time, going on past the ones that fail. Returns what
/// [`fetch`] does.
fn download_all(wanted: &[Wanted], download: impl Fn(&Wanted) -> Result<(), String> + Sync) -> Result<bool, String> {
    let next = AtomicUsize::new(0);
    let failed: Mutex<Vec<(bool, String)>> = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..PICTURES_AT_ONCE.min(wanted.len()) {
            scope.spawn(|| {
                while let Some(one) = wanted.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = download(one) {
                        // The wiki lists it but doesn't have it: asking again
                        // won't help.
                        if one.skin && ["status code 404", "status code 410"].iter().any(|gone| e.contains(gone)) {
                            continue;
                        }
                        lock(&failed).push((one.skin, e));
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap_or_else(PoisonError::into_inner);
    let complete = failed.is_empty();
    match failed.into_iter().find(|(skin, _)| !skin) {
        Some((_, e)) => Err(e),
        None => Ok(complete),
    }
}

/// Downloads one picture to `dest`, which is there in full or not at all.
fn download(wiki: &ureq::Agent, url: &str, dest: &Path) -> Result<(), String> {
    let part = dest.with_extension(format!("{}.part", DOWNLOADS.fetch_add(1, Ordering::Relaxed)));
    let saved = ask(wiki, url, |answer| {
        let mut file = File::create(&part)?;
        io::copy(&mut answer.into_reader(), &mut file)
    })
    .and_then(|_| fs::rename(&part, dest).map_err(|e| e.to_string()));
    if saved.is_err() {
        // Nothing picks an unfinished file up again.
        let _ = fs::remove_file(&part);
    }
    saved.map_err(|e| format!("downloading {url}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty folder of its own for a test.
    fn folder(test: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("live-dps-avatars-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn wanted(file: &str, skin: bool) -> Wanted {
        Wanted { file: file.into(), url: String::new(), skin }
    }

    #[test]
    fn finds_every_avatar_on_the_device() {
        let folder = folder("on-disk");
        for file in ["a_1.png", "a_1_e2.png", "a_1_skin2.png", "a_1_skin1.png", "a_12_skin1.png", "a_1_skin3.4.part", "a_1.skins-checked"] {
            fs::write(folder.join(file), file).unwrap();
        }
        let found: Vec<String> = on_disk(&folder, "a_1").into_iter().map(|b| String::from_utf8(b).unwrap()).collect();
        assert_eq!(found, ["a_1.png", "a_1_e2.png", "a_1_skin1.png", "a_1_skin2.png"]);
        assert!(on_disk(&folder.join("missing"), "a_1").is_empty());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_operator_from_before_skins_is_looked_up_once_more() {
        let folder = folder("marks");
        fs::write(folder.join("a.checked"), "").unwrap();
        assert_eq!(lookup_due(&folder, "a"), Due::First);
        fs::write(mark_of(&folder, "a"), "a").unwrap();
        assert_eq!(lookup_due(&folder, "a"), Due::No);
        // Nothing is asked of the wiki now, so this can't fail.
        assert_eq!(look_up_once(&folder, "a", "A", true), Ok(()));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn new_skins_are_looked_for_after_a_week() {
        let day = Duration::from_secs(24 * 60 * 60);
        let marked = SystemTime::UNIX_EPOCH + 1000 * day;
        assert_eq!(due_after(marked, marked + 6 * day), Due::No);
        assert_eq!(due_after(marked, marked + 8 * day), Due::Again);
        assert_eq!(due_after(marked, marked - 8 * day), Due::No);
    }

    #[test]
    fn one_failed_skin_doesnt_lose_the_rest() {
        let all = [wanted("base", false), wanted("1", true), wanted("2", true), wanted("3", true), wanted("4", true)];
        let got = Mutex::new(Vec::new());
        let attempt = |bad: &str| {
            got.lock().unwrap().clear();
            let result = download_all(&all, |w| {
                if w.file == bad {
                    return Err(format!("no {bad}"));
                }
                got.lock().unwrap().push(w.file.clone());
                Ok(())
            });
            (result, got.lock().unwrap().len())
        };
        assert_eq!(attempt("none"), (Ok(true), 5));
        // Not complete, so it's tried again another time, but not an error.
        assert_eq!(attempt("1"), (Ok(false), 4));
        assert_eq!(attempt("base"), (Err("no base".into()), 4));
    }

    #[test]
    fn two_dont_look_the_same_operator_up_at_once() {
        let turn = Turn::wait_for("same");
        let other = thread::spawn(|| drop(Turn::wait_for("same")));
        drop(Turn::wait_for("another"));
        thread::sleep(Duration::from_millis(50));
        assert!(!other.is_finished());
        drop(turn);
        other.join().unwrap();
    }

    /// Needs the internet: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn fetches_an_operator_with_all_its_skins() {
        let folder = folder("wiki");
        look_up_once(&folder, "char_010_chen", "Ch'en", true).unwrap();
        assert!(on_disk(&folder, "char_010_chen").len() >= 4);
        assert_eq!(lookup_due(&folder, "char_010_chen"), Due::No);
        fs::remove_dir_all(folder).unwrap();
    }
}
