//! Watching the game: pictures from a [`Source`] go to a live session, and
//! its numbers come out a few times a second.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::thread;
use std::time::{Duration, Instant};

use dps_core::{BattleEvent, BattleSnapshot, Enemy, OperatorSetup};
use dps_vision::{HudState, Live};
use serde::Serialize;

use crate::source::{CaptureError, Grab, Place, Source};

/// With no new picture for this long, the last one is read again: a screen
/// that doesn't change (a paused game) sends none, and what it shows still
/// has to be counted.
pub const STILL: f64 = 0.2;

/// A battle that is running never stands still on screen. With its clock
/// running and no new picture for this many seconds, the pictures have
/// stopped coming: the window is hidden, or the game or the capture is
/// stuck. The last picture isn't read again then, so nothing is counted
/// on what can't be seen.
pub const STALLED_AFTER: f64 = 2.0;

/// The numbers go out this often, in seconds, and at once when something
/// changes on screen.
pub const UPDATE_EVERY: f64 = 0.2;

/// A battle counts as off the screen once its buttons have been gone this
/// long, in seconds. They also go for a moment whenever an operator is
/// being placed.
pub const AWAY_AFTER: f64 = 3.0;

/// How long the loop rests between two looks at the source.
const REST: Duration = Duration::from_millis(4);

/// The pictures of the last this many seconds make the "pictures a second"
/// figure.
const RATE_OVER: f64 = 2.0;

/// What the game's window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Screen {
    /// No battle seen yet.
    Looking,
    /// A battle, running or in slow motion.
    Battle,
    /// A battle, paused.
    Paused,
    /// No battle on screen any more: menus, loading, the results.
    Away,
    /// The window can't be read: it's minimised or hidden, or its pictures
    /// have stopped coming.
    Hidden,
}

/// What goes out to the overlay.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Update {
    pub screen: Screen,
    /// The numbers of the battle on screen, or of the last one.
    pub battle: BattleSnapshot,
    /// How many battles have shown so far, this one included.
    pub battles: u32,
    /// The size of the picture being read, in pixels.
    pub width: usize,
    pub height: usize,
    /// How big the game is drawn in it, once a battle has shown: 1 for a
    /// game 1080 pixels tall. Small games are harder to read.
    pub scale: Option<f64>,
    /// New pictures read a second, lately.
    pub pictures_per_second: f64,
    /// Where the game's window is on the screen, while it can be seen.
    pub window: Option<Place>,
    /// An operator was placed a moment ago and its bars still haven't
    /// shown. A panel that lies over the pictures should go until they're
    /// found: they may be under it. Only while the game runs: nothing is
    /// found while it stands still.
    pub looking: bool,
    /// Where the bars of the operators that are followed are in the picture:
    /// a panel over it should keep clear of them.
    pub bars: Vec<Bars>,
    /// The operators on the field whose skills can't be seen, by id: their
    /// bars were never found, or are under such a panel now.
    pub unseen: Vec<String>,
}

/// Where a followed operator's bars are in the picture, in parts of its
/// width and height.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Bars {
    pub id: String,
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// What can be asked of a watch while it runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// Start the numbers over. In a battle, who is on the field stays
    /// known; between battles everything starts afresh.
    NewBattle,
    /// Count the damage against another enemy from here on, with the squad's
    /// profiles for it.
    Enemy(Enemy, Vec<OperatorSetup>),
}

/// What a watch reports while it runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Report {
    /// Something changed on screen, at this many seconds since the watch
    /// began.
    Event { seconds: f64, event: BattleEvent },
    Update(Update),
}

/// A source and a live session, one picture at a time. [`run`] drives one
/// with the real clock.
pub struct Watch<S> {
    source: S,
    live: Live,
    /// When a picture was last read.
    read_at: Option<f64>,
    /// When the last new picture came.
    new_at: Option<f64>,
    /// Since when the pictures have shown no battle.
    gone_since: Option<f64>,
    hidden: bool,
    size: (usize, usize),
    /// When the new pictures of the last [`RATE_OVER`] seconds came.
    news: VecDeque<f64>,
}

impl<S: Source> Watch<S> {
    pub fn new(source: S, live: Live) -> Self {
        Self { source, live, read_at: None, new_at: None, gone_since: None, hidden: false, size: (0, 0), news: VecDeque::new() }
    }

    /// Looks at the source once, at `now` seconds on any steady clock, and
    /// returns what changed on screen.
    pub fn turn(&mut self, now: f64) -> Result<Vec<BattleEvent>, CaptureError> {
        match self.source.grab()? {
            Grab::New => {
                self.hidden = false;
                self.new_at = Some(now);
                self.news.push_back(now);
                Ok(self.read(now))
            }
            Grab::Nothing => {
                // A still screen is read again, but a battle that runs is
                // never still for long: its pictures have stopped coming.
                let runs = self.live.screen().is_some_and(|screen| screen.clock_speed().is_some());
                if runs && self.new_at.is_none_or(|t| now - t >= STALLED_AFTER) {
                    self.hidden = true;
                }
                // Not after a hidden spell: the picture from before it is old.
                let still = !self.hidden && self.read_at.is_some_and(|t| now - t >= STILL);
                Ok(if still { self.read(now) } else { Vec::new() })
            }
            Grab::Hidden => {
                self.hidden = true;
                Ok(Vec::new())
            }
        }
    }

    fn read(&mut self, now: f64) -> Vec<BattleEvent> {
        let Some(frame) = self.source.picture() else {
            return Vec::new();
        };
        self.size = (frame.width(), frame.height());
        self.read_at = Some(now);
        self.live.set_cover(self.source.cover());
        let events = self.live.frame(&frame, now);
        if matches!(self.live.screen(), None | Some(HudState::Absent)) {
            self.gone_since.get_or_insert(now);
        } else {
            self.gone_since = None;
        }
        events
    }

    pub fn control(&mut self, control: Control) {
        match control {
            Control::NewBattle => self.live.count_afresh(),
            Control::Enemy(enemy, setups) => self.live.set_enemy(enemy, &setups),
        }
    }

    /// The numbers as they stand at `now`.
    pub fn update(&mut self, now: f64) -> Update {
        while self.news.front().is_some_and(|&t| now - t > RATE_OVER) {
            self.news.pop_front();
        }
        let gone_for = self.gone_since.map(|t| now - t);
        let screen = screen_of(self.hidden, self.live.screen(), self.live.battles(), gone_for);
        Update {
            screen,
            battle: self.live.snapshot(),
            battles: self.live.battles(),
            width: self.size.0,
            height: self.size.1,
            scale: self.live.reader().layout().map(|layout| layout.scale),
            pictures_per_second: self.news.len() as f64 / RATE_OVER,
            window: if self.hidden { None } else { self.source.place() },
            looking: matches!(self.live.screen(), Some(HudState::Running(_))) && self.live.looking(),
            bars: (self.live.bars().into_iter())
                .map(|(id, [left, top, right, bottom])| Bars { id, left, top, right, bottom })
                .collect(),
            unseen: self.live.unseen(),
        }
    }

    pub fn live(&self) -> &Live {
        &self.live
    }
}

/// What to call the screen. `gone_for` is how long the pictures have
/// shown no battle, in seconds, if they don't.
fn screen_of(hidden: bool, state: Option<HudState>, battles: u32, gone_for: Option<f64>) -> Screen {
    if hidden {
        return Screen::Hidden;
    }
    match state {
        Some(HudState::Running(_) | HudState::Selecting) => Screen::Battle,
        Some(HudState::Paused) => Screen::Paused,
        _ if battles == 0 => Screen::Looking,
        _ if gone_for.is_some_and(|gone| gone >= AWAY_AFTER) => Screen::Away,
        // The buttons are gone for a moment: still the battle.
        _ => Screen::Battle,
    }
}

/// Watches until `stop` is set or the source fails (the window was closed).
/// Everything seen goes to `report`: each change as it happens, and the
/// numbers every [`UPDATE_EVERY`] seconds.
pub fn run<S: Source>(
    source: S,
    live: Live,
    stop: &AtomicBool,
    controls: &Receiver<Control>,
    mut report: impl FnMut(Report),
) -> Result<(), CaptureError> {
    let mut watch = Watch::new(source, live);
    let began = Instant::now();
    let mut updated: Option<f64> = None;
    while !stop.load(Ordering::Relaxed) {
        // With nobody left to ask anything, the watch goes on until `stop`.
        while let Ok(control) = controls.try_recv() {
            watch.control(control);
        }
        let now = began.elapsed().as_secs_f64();
        let events = watch.turn(now)?;
        let news = !events.is_empty();
        for event in events {
            report(Report::Event { seconds: now, event });
        }
        if news || updated.is_none_or(|t| now - t >= UPDATE_EVERY) {
            updated = Some(now);
            report(Report::Update(watch.update(now)));
        }
        thread::sleep(REST);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use dps_core::{AttackProfile, OperatorSetup};
    use dps_vision::testing::{self, battle_screen, Hud, Spec};
    use dps_vision::{Frame, Squad};

    use super::*;

    /// A source that plays a script: for each turn, a picture to show
    /// (`Some`), nothing new (`None`), or the window hidden.
    struct Script {
        turns: VecDeque<Step>,
        shown: Option<Vec<u8>>,
        size: (usize, usize),
        /// Where this app's panel lies over the pictures.
        cover: Option<[f64; 4]>,
    }

    enum Step {
        Show(Vec<u8>),
        Nothing,
        Hidden,
        Closed,
    }

    const W: usize = 64;
    const H: usize = 36;

    impl Source for Script {
        fn grab(&mut self) -> Result<Grab, CaptureError> {
            match self.turns.pop_front().unwrap_or(Step::Nothing) {
                Step::Show(px) => {
                    self.shown = Some(px);
                    Ok(Grab::New)
                }
                Step::Nothing => Ok(Grab::Nothing),
                Step::Hidden => Ok(Grab::Hidden),
                Step::Closed => Err(CaptureError::Closed),
            }
        }

        fn picture(&self) -> Option<Frame<'_>> {
            self.shown.as_deref().map(|px| Frame::packed(self.size.0, self.size.1, px).unwrap())
        }

        fn place(&self) -> Option<Place> {
            Some(Place { x: 40, y: -8, width: W as u32, height: H as u32, front: true })
        }

        fn cover(&self) -> Option<[f64; 4]> {
            self.cover
        }
    }

    fn grey(level: u8) -> Vec<u8> {
        [level, level, level, 255].repeat(W * H)
    }

    fn watch(steps: Vec<Step>) -> Watch<Script> {
        let setup = OperatorSetup {
            id: "a".into(),
            normal: AttackProfile { base_atk: 100.0, ..AttackProfile::default() },
            ..OperatorSetup::default()
        };
        let live = Live::new(Squad::new(), vec![setup], Enemy { def: 0.0, res: 0.0 });
        Watch::new(Script { turns: steps.into(), shown: None, size: (W, H), cover: None }, live)
    }

    /// A watch over drawn battle screens, with "a" and "b" in the squad.
    /// "a" deals 100 a second, 300 with its skill on.
    fn battle_watch(avatars: &[Vec<u8>; 3]) -> Watch<Script> {
        let hits = |atk: f64| AttackProfile { base_atk: atk, ..AttackProfile::default() };
        let setups = vec![
            OperatorSetup { id: "a".into(), normal: hits(100.0), skill: hits(300.0), ..OperatorSetup::default() },
            OperatorSetup { id: "b".into(), ..OperatorSetup::default() },
        ];
        let squad = testing::squad(&[("a", &avatars[0]), ("b", &avatars[1])]);
        let live = Live::new(squad, setups, Enemy { def: 0.0, res: 0.0 });
        Watch::new(Script { turns: VecDeque::new(), shown: None, size: (testing::WIDTH, testing::HEIGHT), cover: None }, live)
    }

    /// Shows one drawn screen for `seconds`, as a game drawing 20 times a
    /// second would: a new picture on every other turn of 40 a second.
    fn show(w: &mut Watch<Script>, clock: &mut f64, px: Vec<u8>, seconds: f64, events: &mut Vec<BattleEvent>) {
        for turn in 0..(seconds * 40.0).round() as usize {
            *clock += 0.025;
            w.source.turns.push_back(if turn % 2 == 0 { Step::Show(px.clone()) } else { Step::Nothing });
            events.extend(w.turn(*clock).unwrap());
        }
    }

    #[test]
    fn nothing_is_read_before_the_first_picture() {
        let mut w = watch(vec![Step::Nothing, Step::Nothing]);
        assert!(w.turn(0.0).unwrap().is_empty());
        assert!(w.turn(5.0).unwrap().is_empty());
        let update = w.update(5.0);
        assert_eq!(update.screen, Screen::Looking);
        assert_eq!((update.width, update.height, update.scale), (0, 0, None));
        assert_eq!(update.pictures_per_second, 0.0);
    }

    #[test]
    fn a_still_screen_is_read_again_after_a_while() {
        let mut w = watch(vec![Step::Show(grey(90))]);
        w.turn(1.0).unwrap();
        assert_eq!(w.read_at, Some(1.0));
        // Too soon to read the same picture again.
        w.turn(1.0 + STILL / 2.0).unwrap();
        assert_eq!(w.read_at, Some(1.0));
        let later = 1.0 + STILL * 1.05;
        w.turn(later).unwrap();
        assert_eq!(w.read_at, Some(later));
        // Read twice, but one picture: the rate counts pictures.
        assert_eq!(w.update(later).pictures_per_second, 1.0 / RATE_OVER);
        assert_eq!((w.update(2.0).width, w.update(2.0).height), (W, H));
    }

    #[test]
    fn a_hidden_window_isnt_read_until_it_shows_again() {
        let mut w = watch(vec![Step::Show(grey(90)), Step::Hidden, Step::Nothing, Step::Nothing, Step::Show(grey(80))]);
        w.turn(1.0).unwrap();
        w.turn(2.0).unwrap();
        assert_eq!(w.update(2.0).screen, Screen::Hidden);
        // Shown again, but no new picture yet: the old one stays unread.
        w.turn(3.0).unwrap();
        w.turn(4.0).unwrap();
        assert_eq!(w.read_at, Some(1.0));
        assert_eq!(w.update(4.0).screen, Screen::Hidden);
        w.turn(5.0).unwrap();
        assert_eq!(w.read_at, Some(5.0));
        assert_eq!(w.update(5.0).screen, Screen::Looking);
    }

    #[test]
    fn pictures_a_second_counts_new_pictures_only() {
        let mut steps = Vec::new();
        for i in 0..40 {
            steps.push(if i % 2 == 0 { Step::Show(grey(90)) } else { Step::Nothing });
        }
        let mut w = watch(steps);
        for i in 0..40 {
            w.turn(i as f64 * 0.05).unwrap();
        }
        // Twenty turns a second, a new picture on every other one.
        assert_eq!(w.update(1.95).pictures_per_second, 10.0);
        // Later, with nothing new, the figure falls away.
        assert_eq!(w.update(10.0).pictures_per_second, 0.0);
    }

    #[test]
    fn a_closed_window_ends_the_watch() {
        let mut w = watch(vec![Step::Show(grey(90)), Step::Closed]);
        w.turn(1.0).unwrap();
        assert_eq!(w.turn(2.0), Err(CaptureError::Closed));
    }

    #[test]
    fn run_reports_until_told_to_stop_and_passes_on_what_is_asked() {
        let setup = OperatorSetup { id: "a".into(), ..OperatorSetup::default() };
        let live = Live::new(Squad::new(), vec![setup], Enemy { def: 0.0, res: 0.0 });
        let source = Script { turns: vec![Step::Show(grey(90))].into(), shown: None, size: (W, H), cover: None };
        let stop = AtomicBool::new(false);
        let (ask, controls) = std::sync::mpsc::channel();
        ask.send(Control::Enemy(Enemy { def: 123.0, res: 0.0 }, Vec::new())).unwrap();
        let mut updates = Vec::new();
        let began = Instant::now();
        let done = run(source, live, &stop, &controls, |report| {
            if let Report::Update(update) = report {
                updates.push(update);
                if updates.len() == 3 {
                    stop.store(true, Ordering::Relaxed);
                }
            }
        });
        assert_eq!(done, Ok(()));
        assert_eq!(updates.len(), 3);
        // The first goes out at once, the others UPDATE_EVERY apart.
        let took = began.elapsed().as_secs_f64();
        assert!((2.0 * UPDATE_EVERY..2.0 * UPDATE_EVERY + 1.0).contains(&took), "{took}");
        assert_eq!(updates[0].battle.enemy.def, 123.0);
        assert_eq!((updates[2].width, updates[2].height), (W, H));
    }

    #[test]
    fn run_ends_with_the_reason_when_the_window_goes() {
        let live = Live::new(Squad::new(), Vec::new(), Enemy { def: 0.0, res: 0.0 });
        let source = Script { turns: vec![Step::Show(grey(90)), Step::Nothing, Step::Closed].into(), shown: None, size: (W, H), cover: None };
        let (_ask, controls) = std::sync::mpsc::channel();
        let done = run(source, live, &AtomicBool::new(false), &controls, |_| {});
        assert_eq!(done, Err(CaptureError::Closed));
    }

    #[test]
    fn a_drawn_battle_comes_through_a_watch_whole() {
        let avatars = [testing::avatar(1), testing::avatar(2), testing::avatar(3)];
        let [a, b, s] = &avatars;
        let mut w = battle_watch(&avatars);
        let all = [Spec::Card(s, 3), Spec::Card(b, 2), Spec::Card(a, 1)];
        let placed = [Spec::Card(s, 3), Spec::Card(b, 2)];
        let cooling = [Spec::Card(s, 3), Spec::Card(b, 2), Spec::Cooldown(a, 1)];
        let own = |running: bool, fill: f64| [(800, 520, running, fill)];
        let (mut clock, mut events) = (50.0, Vec::new());
        let mut play = |hud, cards: &[Spec], bars: &[testing::Bars], seconds| {
            show(&mut w, &mut clock, battle_screen(hud, cards, bars), seconds, &mut events);
        };
        play(Hud::Running, &all, &[], 0.8);
        play(Hud::Selecting, &all, &[], 0.3);
        play(Hud::Running, &placed, &own(false, 0.0), 0.8);
        play(Hud::Running, &placed, &own(false, 1.0), 0.4);
        play(Hud::Selecting, &placed, &own(false, 1.0), 0.3);
        play(Hud::Running, &placed, &own(true, 1.0), 0.4);
        play(Hud::Running, &placed, &own(true, 0.4), 2.0);
        play(Hud::Running, &placed, &own(false, 0.0), 0.4);
        play(Hud::Selecting, &placed, &own(false, 0.1), 0.3);
        play(Hud::Running, &cooling, &[], 0.8);

        let of_a: Vec<&BattleEvent> = events.iter().filter(|e| !matches!(e, BattleEvent::SpeedChanged { .. })).collect();
        let op = || "a".to_string();
        assert_eq!(
            of_a,
            [
                &BattleEvent::Deployed { op: op() },
                &BattleEvent::SkillStarted { op: op() },
                &BattleEvent::SkillEnded { op: op() },
                &BattleEvent::Retreated { op: op() },
            ]
        );
        let update = w.update(clock);
        assert_eq!((update.screen, update.battles), (Screen::Battle, 1));
        assert_eq!((update.width, update.height), (testing::WIDTH, testing::HEIGHT));
        assert!(update.scale.is_some_and(|scale| (scale - 1.0).abs() < 0.05), "{:?}", update.scale);
        assert_eq!(update.pictures_per_second, 20.0);
        let a = &update.battle.operators[0];
        // The skill showed for 2.8 seconds; each end took a reading to be sure of.
        assert!((a.time_skill - 2.4).abs() < 0.25, "{a:?}");
        let expected = 300.0 * a.time_skill;
        assert!((a.total_damage - expected).abs() < 1e-6, "{a:?}");
        assert!(a.total_damage > 0.0);
        assert_eq!(w.live().refused(), 0);

        // Asked for a new battle: the numbers start over.
        w.control(Control::NewBattle);
        let fresh = w.update(clock);
        assert_eq!((fresh.battle.team_total_damage, fresh.battle.game_time), (0.0, 0.0));
        assert_eq!(fresh.battle.operators[0].time_deployed, 0.0);
    }

    #[test]
    fn an_operator_placed_under_the_panel_is_found_when_it_steps_aside() {
        let avatars = [testing::avatar(1), testing::avatar(2), testing::avatar(3)];
        let [a, b, s] = &avatars;
        let mut w = battle_watch(&avatars);
        let all = [Spec::Card(s, 3), Spec::Card(b, 2), Spec::Card(a, 1)];
        let placed = [Spec::Card(s, 3), Spec::Card(b, 2)];
        let own = |running: bool| [(800, 520, running, 1.0)];
        let (mut clock, mut events) = (50.0, Vec::new());
        // The panel lies over the tile the operator is placed on.
        w.source.cover = Some([0.4, 0.4, 0.5, 0.6]);
        show(&mut w, &mut clock, battle_screen(Hud::Running, &all, &[]), 0.8, &mut events);
        show(&mut w, &mut clock, battle_screen(Hud::Selecting, &all, &[]), 0.3, &mut events);
        show(&mut w, &mut clock, battle_screen(Hud::Running, &placed, &own(false)), 0.5, &mut events);
        assert!(events.contains(&BattleEvent::Deployed { op: "a".into() }), "{events:?}");
        show(&mut w, &mut clock, battle_screen(Hud::Running, &placed, &own(false)), 0.6, &mut events);
        let hidden = w.update(clock);
        assert!(hidden.looking && hidden.bars.is_empty() && hidden.unseen.is_empty(), "{hidden:?}");

        // It goes, as asked: the operator is found, and its skill with it.
        w.source.cover = None;
        show(&mut w, &mut clock, battle_screen(Hud::Running, &placed, &own(false)), 1.0, &mut events);
        let found = w.update(clock);
        assert!(!found.looking && found.unseen.is_empty());
        let [bars] = &found.bars[..] else { panic!("{:?}", found.bars) };
        assert_eq!(bars.id, "a");
        let near = |part: f64, px: f64, of: f64| (part * of - px).abs() <= 2.0;
        assert!(near(bars.left, 800.0, 1920.0) && near(bars.top, 520.0, 1080.0), "{bars:?}");
        assert!(near(bars.right, 912.0, 1920.0) && near(bars.bottom, 532.0, 1080.0), "{bars:?}");
        show(&mut w, &mut clock, battle_screen(Hud::Running, &placed, &own(true)), 0.5, &mut events);
        assert!(events.contains(&BattleEvent::SkillStarted { op: "a".into() }));

        // Back over the operator, it hides the skill: that's said, and the
        // skill stops counting until it shows again.
        w.source.cover = Some([0.4, 0.4, 0.5, 0.6]);
        show(&mut w, &mut clock, battle_screen(Hud::Running, &placed, &own(true)), 3.0, &mut events);
        let covered = w.update(clock);
        assert_eq!(covered.unseen, ["a"]);
        assert!(events.contains(&BattleEvent::SkillLost { op: "a".into() }) && !covered.battle.operators[0].skill_active);
        w.source.cover = None;
        show(&mut w, &mut clock, battle_screen(Hud::Running, &placed, &own(true)), 0.5, &mut events);
        assert!(events.contains(&BattleEvent::SkillFound { op: "a".into() }) && w.update(clock).battle.operators[0].skill_active);
        assert_eq!(w.live().refused(), 0);
    }

    #[test]
    fn a_running_battle_whose_pictures_stop_coming_isnt_counted_on() {
        let avatars = [testing::avatar(1), testing::avatar(2), testing::avatar(3)];
        let [a, b, s] = &avatars;
        let mut w = battle_watch(&avatars);
        let all = [Spec::Card(s, 3), Spec::Card(b, 2), Spec::Card(a, 1)];
        let placed = [Spec::Card(s, 3), Spec::Card(b, 2)];
        let own = [(800, 520, false, 0.3)];
        let (mut clock, mut events) = (50.0, Vec::new());
        show(&mut w, &mut clock, battle_screen(Hud::Running, &all, &[]), 0.8, &mut events);
        show(&mut w, &mut clock, battle_screen(Hud::Selecting, &all, &[]), 0.3, &mut events);
        show(&mut w, &mut clock, battle_screen(Hud::Running, &placed, &own), 1.0, &mut events);
        let before = w.update(clock).battle.operators[0].time_deployed;
        assert!(before > 0.5);

        // The game's window is hidden without being minimised, or the game
        // hangs: no more pictures, for a minute.
        for _ in 0..(60 * 40) {
            clock += 0.025;
            w.turn(clock).unwrap();
        }
        let stalled = w.update(clock);
        assert_eq!(stalled.screen, Screen::Hidden);
        assert_eq!(stalled.window, None);
        let counted = stalled.battle.operators[0].time_deployed - before;
        assert!(counted <= STALLED_AFTER + STILL, "{counted} s counted on a picture a minute old");

        // The pictures come back: the battle goes on from here.
        show(&mut w, &mut clock, battle_screen(Hud::Running, &placed, &own), 1.0, &mut events);
        let back = w.update(clock);
        assert_eq!(back.screen, Screen::Battle);
        let more = back.battle.operators[0].time_deployed - stalled.battle.operators[0].time_deployed;
        assert!((1.0..=1.0 + 2.1).contains(&more), "{more}");
    }

    #[test]
    fn a_screen_that_isnt_running_is_read_again_for_as_long_as_it_stands_still() {
        let mut w = watch(vec![Step::Show(grey(90))]);
        let mut clock = 1.0;
        w.turn(clock).unwrap();
        for _ in 0..(30 * 40) {
            clock += 0.025;
            w.turn(clock).unwrap();
        }
        // No battle on it, so no clock to run away: still read, not hidden.
        assert!(w.read_at.is_some_and(|t| clock - t <= STILL + 0.05), "{:?}", w.read_at);
        assert_eq!(w.update(clock).screen, Screen::Looking);
    }

    #[test]
    fn the_battle_is_away_only_after_its_buttons_have_been_gone_a_while() {
        let avatars = [testing::avatar(1), testing::avatar(2), testing::avatar(3)];
        let [a, b, s] = &avatars;
        let mut w = battle_watch(&avatars);
        let all = [Spec::Card(s, 3), Spec::Card(b, 2), Spec::Card(a, 1)];
        let (mut clock, mut events) = (50.0, Vec::new());
        // Menus before any battle, however long: still looking for one.
        show(&mut w, &mut clock, battle_screen(Hud::Away, &[], &[]), AWAY_AFTER + 1.0, &mut events);
        assert_eq!(w.update(clock).screen, Screen::Looking);
        show(&mut w, &mut clock, battle_screen(Hud::Running, &all, &[]), 1.0, &mut events);
        assert_eq!(w.update(clock).screen, Screen::Battle);
        // The buttons go while an operator is being placed.
        show(&mut w, &mut clock, battle_screen(Hud::Away, &all, &[]), AWAY_AFTER - 0.5, &mut events);
        assert_eq!(w.update(clock).screen, Screen::Battle);
        show(&mut w, &mut clock, battle_screen(Hud::Running, &all, &[]), 0.5, &mut events);
        show(&mut w, &mut clock, battle_screen(Hud::Away, &all, &[]), 1.0, &mut events);
        assert_eq!(w.update(clock).screen, Screen::Battle, "the time gone starts over each time");
        // The results screen stays.
        show(&mut w, &mut clock, battle_screen(Hud::Away, &[], &[]), AWAY_AFTER, &mut events);
        assert_eq!(w.update(clock).screen, Screen::Away);
        assert_eq!(w.update(clock).battles, 1);
    }

    #[test]
    fn what_the_screen_is_called() {
        use dps_vision::Speed;
        let running = Some(HudState::Running(Speed::X2));
        assert_eq!(screen_of(true, running, 1, None), Screen::Hidden);
        assert_eq!(screen_of(false, running, 1, None), Screen::Battle);
        assert_eq!(screen_of(false, Some(HudState::Selecting), 1, None), Screen::Battle);
        assert_eq!(screen_of(false, Some(HudState::Paused), 1, None), Screen::Paused);
        assert_eq!(screen_of(false, None, 0, None), Screen::Looking);
        assert_eq!(screen_of(false, Some(HudState::Absent), 0, Some(60.0)), Screen::Looking);
        assert_eq!(screen_of(false, Some(HudState::Absent), 1, Some(AWAY_AFTER - 0.1)), Screen::Battle);
        assert_eq!(screen_of(false, Some(HudState::Absent), 1, Some(AWAY_AFTER)), Screen::Away);
    }

    #[test]
    fn updates_turn_into_the_json_the_page_reads() {
        let mut w = watch(vec![Step::Show(grey(90))]);
        w.turn(1.0).unwrap();
        let json = serde_json::to_value(w.update(1.0)).unwrap();
        assert_eq!(json["screen"], "looking");
        assert_eq!(json["battles"], 0);
        assert_eq!(json["width"], W);
        assert_eq!(json["battle"]["operators"][0]["id"], "a");
        assert_eq!(json["battle"]["team_total_damage"], 0.0);
        assert_eq!(json["window"], serde_json::json!({ "x": 40, "y": -8, "width": 64, "height": 36, "front": true }));
    }

    #[test]
    fn a_hidden_window_has_no_place() {
        let mut w = watch(vec![Step::Show(grey(90)), Step::Hidden]);
        w.turn(1.0).unwrap();
        assert!(w.update(1.0).window.is_some());
        w.turn(2.0).unwrap();
        assert_eq!(w.update(2.0).window, None);
    }
}
