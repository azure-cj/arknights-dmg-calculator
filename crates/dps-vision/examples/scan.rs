//! Prints what the HUD shows over a recording, one line per change.
//!
//! cargo run -p dps-vision --example scan -- <video> [fps] [start] [length]

use std::path::PathBuf;

use dps_vision::hud::{bar_brightness, find_layout, read_speed};
use dps_vision::video::{Span, Video};
use dps_vision::{game_area, Layout};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().expect("usage: scan <video> [fps] [start] [length]"));
    let num = |s: Option<String>| s.map(|s| s.parse::<f64>().expect("number"));
    let fps = num(args.next()).unwrap_or(4.0);
    let start = num(args.next()).unwrap_or(0.0);
    let length = num(args.next());
    let mut video = Video::open(&path, Span { start, length, fps: Some(fps) }).expect("open");
    let mut layout: Option<Layout> = None;
    let mut last = String::new();
    while let Some((t, frame)) = video.next_frame().expect("decode") {
        let Some(game) = game_area(&frame) else {
            report(&mut last, t, "black".into());
            continue;
        };
        if let Some(found) = find_layout(&frame, game) {
            if layout.is_none_or(|l| l.bars != found.bars) {
                println!("{t:>7.2}s  layout: scale {:.3}, pause bars {:?}", found.scale, found.bars);
            }
            layout = Some(found);
        }
        let state = match &layout {
            None => "no HUD yet".to_string(),
            Some(l) => {
                let lum = bar_brightness(&frame, l);
                match read_speed(&frame, l) {
                    Some(s) => format!("running {s:?}"),
                    None if lum >= 200 => "bright, no speed".into(),
                    None if lum >= 60 => format!("dimmed (bars ~{})", lum / 10 * 10),
                    None => "dark".into(),
                }
            }
        };
        report(&mut last, t, state);
    }
}

fn report(last: &mut String, t: f64, state: String) {
    if *last != state {
        println!("{t:>7.2}s  {state}");
        *last = state;
    }
}
