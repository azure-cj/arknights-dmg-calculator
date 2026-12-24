//! Watches a window on screen and prints what the reader sees in it.
//!
//! cargo run --release -p dps-capture --example watch                                  # the windows there are
//! cargo run --release -p dps-capture --example watch -- <seconds> <title> [operator id...]
//!
//! `<title>` is any part of the window's title, in any case. Operators are
//! recognised by the avatars in `data/images` (see the README); without
//! any, only the game's clock is read. To try it without the game, play a
//! recording in a window: `ffplay -loglevel quiet <video>`.
//!
//! With `LIVEDPS_SAVE=<file.png>` set, the last picture taken is saved
//! there at the end: what the reader was given to read.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::Instant;

use dps_capture::watch::{self, Report};
use dps_capture::{window, CaptureError, Grab, Picture, Place, Source};
use dps_core::{AttackProfile, BattleEvent, Enemy, OperatorSetup};
use dps_vision::{Frame, Live, Squad};

/// Passes a source through, saving its last picture when it's dropped.
struct Saving<S: Source> {
    source: S,
    to: Option<PathBuf>,
}

impl<S: Source> Source for Saving<S> {
    fn grab(&mut self) -> Result<Grab, CaptureError> {
        self.source.grab()
    }

    fn picture(&self) -> Option<Frame<'_>> {
        self.source.picture()
    }

    fn place(&self) -> Option<Place> {
        self.source.place()
    }
}

impl<S: Source> Drop for Saving<S> {
    fn drop(&mut self) {
        let (Some(path), Some(frame)) = (&self.to, self.source.picture()) else { return };
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).expect("the file can be made")), frame.width() as u32, frame.height() as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let rows: Vec<u8> = (0..frame.height()).flat_map(|y| &frame.row(y)[..frame.width() * 4]).copied().collect();
        encoder.write_header().and_then(|mut w| w.write_image_data(&rows)).expect("the picture can be written");
        println!("saved the last picture to {}", path.display());
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let windows = window::list();
    let [seconds, title, ids @ ..] = &args[..] else {
        println!("Windows on screen:");
        for w in &windows {
            let size = if w.minimized { "minimised".to_string() } else { format!("{}x{}", w.width, w.height) };
            println!("  {:<12} {:<11} {}", w.app, size, w.title);
        }
        println!("\nusage: watch <seconds> <part of a window's title> [operator id...]");
        return;
    };
    let seconds: f64 = seconds.parse().expect("how many seconds to watch for");
    let wanted = title.to_lowercase();
    let Some(game) = windows.iter().find(|w| w.title.to_lowercase().contains(&wanted)) else {
        eprintln!("no window with \"{title}\" in its title");
        std::process::exit(1);
    };
    println!("watching \"{}\" ({}, {}x{}) for {seconds} s", game.title, game.app, game.width, game.height);

    let images = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/images");
    let mut squad = Squad::new();
    let mut setups = Vec::new();
    for id in ids {
        let pictures: Vec<Picture> = [format!("{id}.png"), format!("{id}_e2.png")]
            .iter()
            .filter_map(|file| fs::read(images.join(file)).ok())
            .map(|bytes| Picture::from_png(&bytes).unwrap_or_else(|e| panic!("{id}: {e}")))
            .collect();
        assert!(!pictures.is_empty(), "no avatar for {id} in {}", images.display());
        squad.add(id.as_str(), &pictures.iter().map(Picture::frame).collect::<Vec<_>>());
        // 100 damage a second, 300 with the skill on: easy to check by eye.
        let hits = |atk: f64| AttackProfile { base_atk: atk, ..AttackProfile::default() };
        setups.push(OperatorSetup { id: id.clone(), name: id.clone(), normal: hits(100.0), skill: hits(300.0), ..OperatorSetup::default() });
    }
    let live = Live::new(squad, setups, Enemy { def: 0.0, res: 0.0 });

    let source = match window::open(game.id) {
        Ok(source) => Saving { source, to: std::env::var_os("LIVEDPS_SAVE").map(PathBuf::from) },
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let stop = AtomicBool::new(false);
    let (_ask, controls) = channel();
    let began = Instant::now();
    let mut said = String::new();
    let mut last = None;
    let done = watch::run(source, live, &stop, &controls, |report| match report {
        Report::Event { seconds, event } => {
            let what = match event {
                BattleEvent::Deployed { op } => format!("{op} placed"),
                BattleEvent::Retreated { op } => format!("{op} left"),
                BattleEvent::SkillStarted { op } => format!("{op} skill on"),
                BattleEvent::SkillEnded { op } => format!("{op} skill off"),
                BattleEvent::SkillLost { op } => format!("{op} skill out of sight"),
                BattleEvent::SkillFound { op } => format!("{op} skill in sight again"),
                BattleEvent::SpeedChanged { speed } => format!("speed {speed}"),
                BattleEvent::Paused => "clock stopped".into(),
                BattleEvent::Resumed => "clock running".into(),
                other => format!("{other:?}"),
            };
            println!("{seconds:8.2}  {what}");
        }
        Report::Update(update) => {
            let line = format!("{:?}, {}x{}", update.screen, update.width, update.height);
            if line != said {
                println!("{:8.2}  [{line}, {:.0} pictures a second]", began.elapsed().as_secs_f64(), update.pictures_per_second);
                said = line;
            }
            if began.elapsed().as_secs_f64() >= seconds {
                stop.store(true, Ordering::Relaxed);
            }
            last = Some(update);
        }
    });
    if let Err(e) = done {
        println!("stopped: {e}");
    }
    let Some(update) = last else { return };
    let b = &update.battle;
    println!(
        "\n{} battle(s); game time {:.1} s; {:.1} pictures a second at the end",
        update.battles, b.game_time, update.pictures_per_second
    );
    for o in &b.operators {
        println!(
            "  {:<24} on field {:6.1} s, skill {:6.1} s, damage {:8.0}{}",
            o.id,
            o.time_deployed,
            o.time_skill,
            o.total_damage,
            if o.deployed { " (still on the field)" } else { "" }
        );
    }
}
