//! Checks against real recordings in `data/footage/<video id>/video.mp4`.
//! They're ignored by default: the footage isn't in the repository (it
//! belongs to the people who recorded it), and they need ffmpeg. The
//! operator checks also need the squad's avatars in `data/images` (wiki art,
//! kept out of the repository too).
//!
//! The clips (YouTube ids):
//! - iNjTIJvJI48: TD-8, 1920x1080, English; switches between 1x and 2x.
//! - FlSP_pnkjss: 17-13, 1728x1080 (16:10), English; pauses a lot.
//! - BE6z7FnSxko: TD-8, phone screen letterboxed into 1920x1080, Japanese.
//! - 0D5Pwp027j0: PA-7, 1920x1080, English; places many operators.
//!
//! cargo test -p dps-vision --release -- --ignored

use std::path::{Path, PathBuf};

use dps_core::{AttackProfile, Battle, BattleEvent, Enemy, OperatorSetup};
use dps_vision::hud::dp_bar_fill;
use dps_vision::video::{Span, Video};
use dps_vision::{Frame, HudState, Layout, Live, Reader, Speed, Squad};

fn clip(id: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/footage");
    let path = root.join(id).join("video.mp4");
    assert!(path.exists(), "{} is missing; see the comment at the top of this file", path.display());
    path
}

/// The confirmed states over a stretch of a clip, without repeats, and the
/// last layout seen.
fn states(id: &str, start: f64, length: f64, fps: f64) -> (Vec<HudState>, Option<Layout>) {
    let mut video = Video::open(&clip(id), Span { start, length: Some(length), fps: Some(fps) }).unwrap();
    let mut reader = Reader::new();
    let mut seen: Vec<HudState> = Vec::new();
    while let Some((_, frame)) = video.next_frame().unwrap() {
        reader.read(&frame);
        if let Some(s) = reader.state() {
            if seen.last() != Some(&s) {
                seen.push(s);
            }
        }
    }
    (seen, reader.layout().copied())
}

#[test]
#[ignore]
fn reads_speed_changes_on_a_16_9_screen() {
    // The player starts at 1x, goes to 2x, and switches back and forth.
    let (seen, layout) = states("iNjTIJvJI48", 11.0, 50.0, 10.0);
    let layout = layout.expect("found the HUD");
    assert!((layout.scale - 1.0).abs() < 0.03, "scale {}", layout.scale);
    assert_eq!(seen[0], HudState::Absent);
    assert_eq!(seen[1], HudState::Running(Speed::X1));
    assert_eq!(seen[2], HudState::Running(Speed::X2));
    assert!(seen.contains(&HudState::Selecting));
    assert!(seen.windows(2).any(|w| w == [HudState::Running(Speed::X2), HudState::Running(Speed::X1)]));
}

#[test]
#[ignore]
fn reads_pauses_on_a_16_10_screen() {
    let (seen, layout) = states("FlSP_pnkjss", 165.0, 25.0, 10.0);
    let layout = layout.expect("found the HUD");
    assert!((layout.scale - 0.9).abs() < 0.03, "scale {}", layout.scale);
    assert!(seen.iter().filter(|&&s| s == HudState::Paused).count() >= 3, "{seen:?}");
    assert!(seen.contains(&HudState::Running(Speed::X1)));
}

#[test]
#[ignore]
fn reads_a_letterboxed_phone_recording() {
    let (seen, layout) = states("BE6z7FnSxko", 10.0, 20.0, 10.0);
    let layout = layout.expect("found the HUD");
    assert_eq!((layout.game.y, layout.game.h), (108, 864));
    assert!((layout.scale - 0.87).abs() < 0.03, "scale {}", layout.scale);
    assert!(seen.contains(&HudState::Running(Speed::X2)));
}

/// Feeds the reader's events to the tracker and compares its game clock with
/// the DP bar over the same frames.
fn clock_ratio(id: &str, start: f64, length: f64) -> f64 {
    let fps = 30.0;
    let mut video = Video::open(&clip(id), Span { start, length: Some(length), fps: Some(fps) }).unwrap();
    let mut reader = Reader::new();
    let mut battle = Battle::new(Enemy { def: 0.0, res: 0.0 }, Vec::new());
    let (mut game, mut dp) = (0.0, 0.0);
    let mut last_fill: Option<f64> = None;
    let mut first = true;
    while let Some((_, frame)) = video.next_frame().unwrap() {
        let before = battle.game_time();
        for e in reader.read(&frame) {
            battle.apply(e).unwrap();
        }
        if !first {
            battle.tick(1.0 / fps);
        }
        first = false;
        let running = reader.state().and_then(HudState::clock_speed).is_some();
        let fill = reader.layout().and_then(|l| dp_bar_fill(&frame, l)).filter(|_| running);
        let step = match (last_fill, fill) {
            (Some(a), Some(b)) if b >= a - 0.02 => Some((b - a).max(0.0)),
            (Some(a), Some(b)) if a >= 0.6 && b <= 0.4 => Some(1.0 - a + b),
            _ => None,
        };
        if let Some(step) = step {
            dp += step;
            game += battle.game_time() - before;
        }
        last_fill = fill;
    }
    assert!(dp > 20.0, "too little DP bar to compare: {dp:.1}");
    game / dp
}

#[test]
#[ignore]
fn game_clock_matches_the_dp_bar() {
    // Stretches where DP stays below its cap of 99, so the bar keeps moving.
    for (id, start, length) in [
        ("iNjTIJvJI48", 10.0, 80.0),
        ("FlSP_pnkjss", 0.0, 205.0),
        ("BE6z7FnSxko", 10.0, 50.0),
        ("0D5Pwp027j0", 10.0, 110.0),
    ] {
        let ratio = clock_ratio(id, start, length);
        assert!((ratio - 1.0).abs() < 0.03, "{id}: reader/DP bar = {ratio:.3}");
    }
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

/// The squad, with each operator's avatars, skins included.
fn squad(ids: &[&str]) -> Squad {
    let images = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/images");
    let mut squad = Squad::new();
    for id in ids {
        let mut pictures: Vec<Video> = avatars_of(&images, id)
            .iter()
            .map(|p| Video::open(p, Span::default()).unwrap())
            .collect();
        assert!(!pictures.is_empty(), "no avatar for {id} in {}", images.display());
        let avatars: Vec<Frame> = pictures.iter_mut().map(|v| v.next_frame().unwrap().expect("an image").1).collect();
        squad.add(*id, &avatars);
    }
    squad
}

/// What the operators do over a stretch of a clip, with the times: placed,
/// leaving, and their skills starting and ending. The events also go to a
/// battle tracker, which refuses a skill for an operator that isn't on the
/// field.
fn operator_events(id: &str, start: f64, length: f64, squad: Squad) -> Vec<(f64, String)> {
    let mut video = Video::open(&clip(id), Span { start, length: Some(length), fps: Some(10.0) }).unwrap();
    let setups = (0..squad.len()).map(|m| OperatorSetup { id: squad.id(m).to_string(), ..OperatorSetup::default() });
    let mut battle = Battle::new(Enemy { def: 0.0, res: 0.0 }, setups.collect());
    let mut reader = Reader::with_squad(squad);
    let mut events = Vec::new();
    while let Some((t, frame)) = video.next_frame().unwrap() {
        for e in reader.read(&frame) {
            battle.apply(e.clone()).unwrap_or_else(|error| panic!("{error} at {t:.1}s"));
            match e {
                BattleEvent::Deployed { op } => events.push((t, format!("deployed {op}"))),
                BattleEvent::Retreated { op } => events.push((t, format!("retreated {op}"))),
                BattleEvent::SkillStarted { op } => events.push((t, format!("skill on {op}"))),
                BattleEvent::SkillEnded { op } => events.push((t, format!("skill off {op}"))),
                _ => {}
            }
        }
        battle.tick(0.1);
    }
    events
}

/// The same, the way live mode reads: 30 frames a second, with the operators
/// read about ten times a second, and sooner while a skill seems to change.
fn live_events(id: &str, start: f64, length: f64, squad: Squad) -> Vec<(f64, String)> {
    let mut video = Video::open(&clip(id), Span { start, length: Some(length), fps: Some(30.0) }).unwrap();
    let setups = (0..squad.len()).map(|m| OperatorSetup { id: squad.id(m).to_string(), ..OperatorSetup::default() });
    let mut live = Live::new(squad.clone(), setups.collect(), Enemy { def: 0.0, res: 0.0 });
    let mut events = Vec::new();
    while let Some((t, frame)) = video.next_frame().unwrap() {
        for e in live.frame(&frame, t) {
            match e {
                BattleEvent::Deployed { op } => events.push((t, format!("deployed {op}"))),
                BattleEvent::Retreated { op } => events.push((t, format!("retreated {op}"))),
                BattleEvent::SkillStarted { op } => events.push((t, format!("skill on {op}"))),
                BattleEvent::SkillEnded { op } => events.push((t, format!("skill off {op}"))),
                _ => {}
            }
        }
    }
    assert_eq!(live.refused(), 0);
    events
}

/// The events read the plain way and the live way, at the same time.
fn both_ways(id: &str, start: f64, length: f64, squad: Squad) -> [Vec<(f64, String)>; 2] {
    std::thread::scope(|scope| {
        let live = scope.spawn(|| live_events(id, start, length, squad.clone()));
        [operator_events(id, start, length, squad.clone()), live.join().unwrap()]
    })
}

/// The events must come in this order, each between its two times (seconds
/// into the clip), with nothing else.
fn check(got: &[(f64, String)], want: &[(f64, f64, &str)]) {
    let names: Vec<&str> = got.iter().map(|(_, e)| e.as_str()).collect();
    let wanted: Vec<&str> = want.iter().map(|w| w.2).collect();
    assert_eq!(names, wanted, "events: {got:?}");
    for ((t, e), (from, to, _)) in got.iter().zip(want) {
        assert!((from..=to).contains(&t), "{e} at {t:.1}s, expected {from}-{to}s");
    }
}

#[test]
#[ignore]
fn sees_an_operator_placed_and_using_its_skill() {
    // Ch'en the Dawnstreak is placed at about 23.5 s. Her skill bar turns
    // orange at 35.4, 58.1 and 84.9 s, and is back to empty green at 42.2
    // and 67.7 s.
    for events in both_ways("iNjTIJvJI48", 10.0, 80.0, squad(&["char_1050_chen3"])) {
    check(
        &events,
        &[
            (23.0, 25.5, "deployed char_1050_chen3"),
            (35.3, 36.0, "skill on char_1050_chen3"),
            (42.1, 42.8, "skill off char_1050_chen3"),
            (58.0, 58.7, "skill on char_1050_chen3"),
            (67.6, 68.3, "skill off char_1050_chen3"),
            (84.8, 85.5, "skill on char_1050_chen3"),
        ],
    );
    }
}

#[test]
#[ignore]
fn sees_operators_placed_and_using_skills_on_a_phone_recording() {
    // When SilverAsh is placed a new device card shows up, so a device card
    // slides into his place. Pramanix's card swaps places with the robot's
    // under a swirling effect before she's placed. The robot's card never
    // matches THRM-EX's avatar, so it stays unknown.
    //
    // The three stand on tiles one above the other, on ice the colour of
    // their health bars. Skill bars turn orange at 24.5 s (SilverAsh),
    // 36.0 s (Haruka) and 49.3 s (Pramanix), and are back to green at
    // 48.0 s (SilverAsh) and 49.8 s (Haruka).
    let ids = ["char_1045_svash2", "char_1046_sbell2", "char_4202_haruka", "char_376_therex"];
    for events in both_ways("BE6z7FnSxko", 8.0, 50.0, squad(&ids)) {
    check(
        &events,
        &[
            (20.5, 22.0, "deployed char_1045_svash2"),
            (24.4, 25.1, "skill on char_1045_svash2"),
            (26.3, 27.5, "deployed char_1046_sbell2"),
            (28.4, 29.5, "deployed char_4202_haruka"),
            (35.9, 36.6, "skill on char_4202_haruka"),
            (47.9, 48.6, "skill off char_1045_svash2"),
            (49.2, 49.9, "skill on char_1046_sbell2"),
            (49.7, 50.4, "skill off char_4202_haruka"),
        ],
    );
    }
}

#[test]
#[ignore]
fn sees_operators_placed_and_leaving_through_subtitles() {
    // Subtitles burned into the video cover the bar now and then, which
    // holds some events back: Yato is placed at 48.7 s and leaves at about
    // 52.2 s. Yato and Durin have no skills, so none may be reported, though
    // operators around them use theirs and the blue box around the tile to
    // defend lights up like a health bar each time one is placed.
    for events in both_ways("0D5Pwp027j0", 30.0, 90.0, squad(&["char_502_nblade", "char_501_durin"])) {
    check(
        &events,
        &[
            (48.5, 51.0, "deployed char_502_nblade"),
            (52.0, 54.0, "retreated char_502_nblade"),
            (80.0, 81.5, "deployed char_502_nblade"),
            (83.5, 85.0, "retreated char_502_nblade"),
            (90.5, 92.0, "deployed char_501_durin"),
            (107.5, 108.5, "deployed char_502_nblade"),
            (108.5, 110.0, "retreated char_502_nblade"),
        ],
    );
    }
}

#[test]
#[ignore]
fn sees_operators_wearing_skins() {
    // Spot and Caper both wear a skin here, so neither their base nor their
    // Elite 2 avatar is on the card. Spot is placed at 34.8 s and Caper at
    // 41.6 s; the player starts Caper's skill at 53.3 s.
    let events = operator_events("0D5Pwp027j0", 30.0, 30.0, squad(&["char_284_spot", "char_4100_caper"]));
    check(
        &events,
        &[
            (34.5, 36.0, "deployed char_284_spot"),
            (41.4, 42.9, "deployed char_4100_caper"),
            (53.2, 54.2, "skill on char_4100_caper"),
        ],
    );
}

#[test]
#[ignore]
fn a_live_session_counts_skill_time_on_the_games_clock() {
    // Ch'en the Dawnstreak's skill bar is orange from 35.4 to 42.2 s of the
    // video and from 58.1 to 67.7 s, with the game at 2x but for 0.6 s of
    // slow motion at the end of the first stretch: about 12.3 and 19.2
    // seconds on the game's clock. (The player ends the first use early;
    // the bar drains at the same rate both times.)
    let id = "char_1050_chen3";
    let hits = |atk: f64| AttackProfile { base_atk: atk, ..AttackProfile::default() };
    let setup = OperatorSetup { id: id.into(), normal: hits(100.0), skill: hits(300.0), ..OperatorSetup::default() };
    let mut live = Live::new(squad(&[id]), vec![setup], Enemy { def: 0.0, res: 0.0 });
    let mut video = Video::open(&clip("iNjTIJvJI48"), Span { start: 10.0, length: Some(80.0), fps: Some(30.0) }).unwrap();
    let mut skill_time_at_each_end = Vec::new();
    while let Some((t, frame)) = video.next_frame().unwrap() {
        for event in live.frame(&frame, t) {
            if matches!(event, BattleEvent::SkillEnded { .. }) {
                skill_time_at_each_end.push(live.snapshot().operators[0].time_skill);
            }
        }
    }
    assert_eq!((live.battles(), live.refused()), (1, 0));
    let [first, both] = skill_time_at_each_end[..] else { panic!("skill ends: {skill_time_at_each_end:?}") };
    let second = both - first;
    assert!((first - 12.3).abs() < 0.7, "first use: {first:.2} s of game time");
    assert!((second - 19.2).abs() < 0.7, "second use: {second:.2} s of game time");

    let snapshot = live.snapshot();
    let chen = &snapshot.operators[0];
    // She's on the field with her third use running when the stretch ends.
    assert!(chen.deployed && chen.skill_active, "{chen:?}");
    let expected = 300.0 * chen.time_skill;
    assert!((chen.total_damage - expected).abs() < 1e-6, "{chen:?}");
}
