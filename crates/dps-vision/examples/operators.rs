//! Runs the screen reader with a squad over a recording and prints what it
//! sees in the deploy bar, whose bars it follows on the field, and the
//! events it sends: operators placed and leaving, and their skills.
//!
//! cargo run --release -p dps-vision --example operators -- <video> <fps> <start> <length> <operator id>...
//!
//! Avatars come from data/images: <id>.png, and <id>_e2.png and
//! <id>_skin<name>.png where there are any.

use std::path::{Path, PathBuf};

use dps_vision::video::{Span, Video};
use dps_vision::{Frame, Reader, Squad};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let path = PathBuf::from(&a[0]);
    let fps: f64 = a[1].parse().unwrap();
    let start: f64 = a[2].parse().unwrap();
    let length: f64 = a[3].parse().unwrap();
    let images = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/images");

    let mut squad = Squad::new();
    for id in &a[4..] {
        let mut pictures: Vec<Video> = avatars_of(&images, id)
            .iter()
            .map(|p| Video::open(p, Span::default()).unwrap())
            .collect();
        assert!(!pictures.is_empty(), "no avatar for {id}");
        let frames: Vec<Frame> = pictures.iter_mut().map(|v| v.next_frame().unwrap().expect("an image").1).collect();
        squad.add(id.clone(), &frames);
    }

    let mut video = Video::open(&path, Span { start, length: Some(length), fps: Some(fps) }).unwrap();
    let mut reader = Reader::with_squad(squad);
    let mut last_line = String::new();
    let mut followed: Vec<(usize, (usize, usize))> = Vec::new();
    let (mut frames, mut spent) = (0u32, std::time::Duration::ZERO);
    while let Some((t, frame)) = video.next_frame().unwrap() {
        let began = std::time::Instant::now();
        let events = reader.read(&frame);
        spent += began.elapsed();
        frames += 1;
        let line = match reader.bar() {
            None => "(bar not read)".to_string(),
            Some(bar) => {
                let cards: Vec<String> = bar
                    .cards
                    .iter()
                    .rev()
                    .map(|c| {
                        let what = if c.cooldown {
                            "CD".to_string()
                        } else {
                            match reader.squad().identify(c) {
                                Some((m, score)) => format!("{}({score:.2})", short(reader.squad().id(m))),
                                None => {
                                    let best = reader.squad().scores(c).into_iter().fold(-1.0, f64::max);
                                    format!("?({best:.2})")
                                }
                            }
                        };
                        format!("{}:{what}", c.slot)
                    })
                    .collect();
                let gap = if bar.packed() == bar.cards.len() { "" } else { "GAP " };
                format!("{gap}{}", cards.join(" "))
            }
        };
        // Print bar changes, ignoring small score wobbles.
        let key_of = |l: &str| l.split(' ').map(|w| w.split('(').next().unwrap().to_string()).collect::<Vec<_>>().join(" ");
        let (key, last_key) = (key_of(&line), key_of(&last_line));
        if key != last_key {
            println!("{t:7.2}  {line}");
            last_line = line;
        }
        for e in events {
            println!("{t:7.2}  >>> {e:?}");
        }
        let mut now: Vec<(usize, (usize, usize))> = reader.followed().collect();
        now.sort_unstable();
        if now != followed {
            let places: Vec<String> =
                now.iter().map(|&(m, (x, y))| format!("{} at {x},{y}", short(reader.squad().id(m)))).collect();
            println!("{t:7.2}  following the bars of: {}", places.join("; "));
            followed = now;
        }
    }
    println!("{frames} frames, {:.1} ms each to read", spent.as_secs_f64() * 1000.0 / frames.max(1) as f64);
}

/// The operator's avatars: `<id>.png`, `<id>_e2.png` when there is one, and
/// a `<id>_skin<name>.png` for each skin.
fn avatars_of(images: &Path, id: &str) -> Vec<PathBuf> {
    let files = std::fs::read_dir(images).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
    let mut mine: Vec<String> = files
        .filter(|f| {
            let rest = f.strip_prefix(id).and_then(|rest| rest.strip_suffix(".png"));
            rest.is_some_and(|rest| rest.is_empty() || rest == "_e2" || rest.starts_with("_skin"))
        })
        .collect();
    mine.sort_unstable();
    mine.iter().map(|f| images.join(f)).collect()
}

fn short(id: &str) -> &str {
    id.splitn(3, '_').nth(2).unwrap_or(id)
}
