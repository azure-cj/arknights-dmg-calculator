//! Runs the screen reader over a recording, feeds its events to the live
//! tracker, and checks the tracker's game clock against the DP bar (which
//! fills once per game second in normal stages).
//!
//! cargo run --release -p dps-vision --example clock -- <video> [fps] [window seconds]

use std::path::PathBuf;

use dps_core::{Battle, Enemy};
use dps_vision::video::{Span, Video};
use dps_vision::hud::dp_bar_fill;
use dps_vision::{HudState, Reader};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().expect("usage: clock <video> [fps] [window seconds]"));
    let fps: f64 = args.next().map(|s| s.parse().expect("fps")).unwrap_or(10.0);
    let window: f64 = args.next().map(|s| s.parse().expect("window")).unwrap_or(10.0);
    let mut video = Video::open(&path, Span { fps: Some(fps), ..Default::default() }).expect("open");

    let mut reader = Reader::new();
    let mut battle = Battle::new(Enemy { def: 0.0, res: 0.0 }, Vec::new());
    let mut prev_t: Option<f64> = None;
    let mut dp = DpClock::default();
    let (mut win_start, mut win_game, mut win_dp) = (0.0, 0.0, 0.0);
    let (mut win_min, mut win_max) = (f64::MAX, f64::MIN);
    let (mut total_game, mut total_dp) = (0.0, 0.0);
    println!("  window        reader   DP bar   ratio  states");
    let mut states = String::new();
    while let Some((t, frame)) = video.next_frame().expect("decode") {
        let before = battle.game_time();
        // A change is confirmed one frame after it first shows, so it applies
        // to the time since the previous frame: apply first, then tick.
        for event in reader.read(&frame) {
            battle.apply(event).expect("clock events always apply");
        }
        if let Some(p) = prev_t {
            battle.tick(t - p);
        }
        prev_t = Some(t);
        let state = reader.state();
        let tag = match state {
            Some(HudState::Running(s)) => format!("{s:?}"),
            Some(HudState::Selecting) => "sel".into(),
            Some(HudState::Paused) => "P".into(),
            Some(HudState::Absent) | None => "-".into(),
        };
        if !states.ends_with(&tag) {
            if !states.is_empty() {
                states.push(' ');
            }
            states.push_str(&tag);
        }
        let running = matches!(state, Some(HudState::Running(_)) | Some(HudState::Selecting));
        let fill = reader.layout().and_then(|l| dp_bar_fill(&frame, l));
        // Compare only the steps where the bar could be read at both ends;
        // it's hidden for a moment whenever an operator is placed.
        if let Some(step) = dp.advance(fill, running) {
            win_dp += step;
            win_game += battle.game_time() - before;
        }
        if let (Some(f), true) = (fill, running) {
            win_min = win_min.min(f);
            win_max = win_max.max(f);
        }
        if t - win_start >= window {
            // A bar that doesn't move while the game runs means DP is maxed
            // (99) and the bar stopped counting.
            let maxed = win_game > 1.0 && win_max - win_min < 0.05;
            let ratio = if win_dp > 0.5 { format!("{:>6.3}", win_game / win_dp) } else { "     -".into() };
            println!(
                "{:>6.1}-{:<6.1} {:>7.2} {:>8.2}  {}  {}{}",
                win_start,
                t,
                win_game,
                win_dp,
                ratio,
                states,
                if maxed { "  (DP maxed, skipped)" } else { "" }
            );
            if !maxed && win_dp > 0.5 {
                total_game += win_game;
                total_dp += win_dp;
            }
            win_start = t;
            win_game = 0.0;
            win_dp = 0.0;
            win_min = f64::MAX;
            win_max = f64::MIN;
            states.clear();
        }
    }
    println!("total (windows with a moving DP bar): reader {total_game:.1} s, DP bar {total_dp:.1} s, ratio {:.3}", total_game / total_dp);
}

/// Counts game seconds from the DP bar: its fill grows with game time and
/// wraps to empty with each new DP.
#[derive(Default)]
struct DpClock {
    last: Option<f64>,
}

impl DpClock {
    /// Game seconds since the previous frame, or `None` when the bar couldn't
    /// be read on both frames.
    fn advance(&mut self, fill: Option<f64>, running: bool) -> Option<f64> {
        let (Some(fill), true) = (fill, running) else {
            self.last = None;
            return None;
        };
        let last = self.last.replace(fill)?;
        if fill >= last - 0.02 {
            Some((fill - last).max(0.0))
        } else if last >= 0.6 && fill <= 0.4 {
            Some((1.0 - last) + fill)
        } else {
            // The bar jumped back: something covered part of it.
            None
        }
    }
}
