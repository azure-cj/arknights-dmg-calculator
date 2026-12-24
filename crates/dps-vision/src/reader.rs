//! Turns what the HUD shows into events for the live tracker.

use dps_core::BattleEvent;

use crate::cards::{self, Bar, Card};
use crate::deploys::Deploys;
use crate::field;
use crate::frame::{Frame, Rect};
use crate::hud::{self, HudState, Layout};
use crate::skills::{SkillChange, Skills};
use crate::squad::Squad;

/// Frames a new reading must hold before it counts, so a single odd frame
/// while a button fades doesn't flip the state.
pub const CONFIRM_FRAMES: u32 = 2;

/// How many readings a card whose boxes can't be found is kept in the bar
/// for, as long as the place it was in looks the same: a mouse pointer
/// doesn't rest on a card for longer.
const HIDDEN_FRAMES: u32 = 30;

/// Reads frames one after another and reports changes to the game clock and,
/// given the squad, operators being placed, leaving the field and using
/// their skills. Use a new reader for each battle.
pub struct Reader {
    layout: Option<Layout>,
    clock: Clock,
    squad: Squad,
    deploys: Deploys,
    skills: Skills,
    bar: Option<Bar>,
    /// Each card of the deploy bar as it was last found, and how many
    /// readings ago, for telling a card that's hidden from one that's gone.
    cards_seen: Vec<(Card, u32)>,
    /// The HUD size as the cards last measured it: closer than the pause
    /// icon's, which can read a few percent small.
    scale: Option<f64>,
    /// The frame's size and the game's place in it when the operators were
    /// last read: a live window can be resized in the middle of a battle.
    sized: Option<(usize, usize, Rect)>,
    /// Operators are read on every this many frames.
    every: u32,
    frames: u32,
}

impl Default for Reader {
    fn default() -> Self {
        Self {
            layout: None,
            clock: Clock::default(),
            squad: Squad::default(),
            deploys: Deploys::default(),
            skills: Skills::default(),
            bar: None,
            cards_seen: Vec::new(),
            scale: None,
            sized: None,
            every: 1,
            frames: 0,
        }
    }
}

impl Reader {
    /// A reader for the game clock only.
    pub fn new() -> Self {
        Self::default()
    }

    /// A reader that also follows the squad's operators: through the deploy
    /// bar, and through the bars under them on the field.
    pub fn with_squad(squad: Squad) -> Self {
        Self { squad, ..Self::default() }
    }

    /// Reads operators on every `n`th frame only. Their changes are counted
    /// in readings, which suits about ten a second: pass 3 when feeding 30
    /// frames a second. The clock is still read on every frame.
    pub fn operators_every(mut self, n: u32) -> Self {
        self.every = n.max(1);
        self
    }

    /// Reads one frame and returns the events for any change it confirms.
    ///
    /// A change is confirmed on the frame after it first shows, so it already
    /// held for the time since the previous frame: apply these events to the
    /// tracker first, then tick that time. Read at least 10 frames a second;
    /// 30 keeps the clock within about 2% of the game's.
    pub fn read(&mut self, frame: &Frame) -> Vec<BattleEvent> {
        self.frames = self.frames.wrapping_add(1);
        self.read_with(frame, self.frames.is_multiple_of(self.every))
    }

    /// Reads one frame like [`Reader::read`], reading the operators only if
    /// `operators` is set: for callers that pace those readings by the clock
    /// instead of by counting frames.
    pub fn read_with(&mut self, frame: &Frame, operators: bool) -> Vec<BattleEvent> {
        let seen = hud::read(frame, &mut self.layout);
        let mut events = self.clock.update(seen);
        self.bar = None;
        if self.squad.is_empty() {
            return events;
        }
        // Read the bar and the field only while the battle runs normally:
        // selecting or placing an operator dims the screen and tilts the
        // view, and changes show once that's done.
        let (Some(layout), HudState::Running(_)) = (self.layout, seen) else {
            self.skills.pause();
            return events;
        };
        if operators {
            // A frame of another size than the last: the window was resized.
            // What is remembered by its place in the picture moves along,
            // and the cards are looked at afresh.
            let size = (frame.width(), frame.height());
            let mut moved = Vec::new();
            if let Some((_, _, game)) = self.sized.filter(|&(w, h, _)| (w, h) != size) {
                moved = self.skills.moved(game, layout.game);
                self.cards_seen.clear();
                self.scale = None;
            }
            self.sized = Some((size.0, size.1, layout.game));
            let mut bar = cards::read_bar(frame, &layout);
            for (_, age) in &mut self.cards_seen {
                *age += 1;
            }
            self.cards_seen.retain(|(c, age)| *age <= HIDDEN_FRAMES && bar.cards.iter().all(|b| b.slot != c.slot));
            self.cards_seen.extend(bar.cards.iter().map(|c| (c.clone(), 0)));
            let seen: Vec<Card> = self.cards_seen.iter().map(|(c, _)| c.clone()).collect();
            cards::keep_hidden(frame, &mut bar, &seen);
            if let (Some(card), true) = (bar.cards.first(), bar.packed() == bar.cards.len()) {
                self.scale = Some(card.scale);
            }
            let scale = self.scale.unwrap_or(layout.scale);
            let changes = self.deploys.update(&bar, &self.squad);
            let bars = field::read_bars(frame, &Layout { scale, ..layout });
            let skills = self.skills.update(&bars, &changes, self.deploys.in_bar(), scale);
            let op = |m: usize| self.squad.id(m).to_string();
            events.extend(changes.iter().map(|change| change.event(&self.squad)));
            events.extend(moved.iter().chain(&skills).map(|&skill| match skill {
                SkillChange::Started(m) => BattleEvent::SkillStarted { op: op(m) },
                SkillChange::Ended(m) => BattleEvent::SkillEnded { op: op(m) },
                SkillChange::Lost(m) => BattleEvent::SkillLost { op: op(m) },
                SkillChange::Found(m) => BattleEvent::SkillFound { op: op(m) },
            }));
            self.bar = Some(bar);
        }
        events
    }

    /// The last confirmed state, if any.
    pub fn state(&self) -> Option<HudState> {
        self.clock.state
    }

    pub fn layout(&self) -> Option<&Layout> {
        self.layout.as_ref()
    }

    pub fn squad(&self) -> &Squad {
        &self.squad
    }

    /// The deploy bar as read on the last frame, if it was read.
    pub fn bar(&self) -> Option<&Bar> {
        self.bar.as_ref()
    }

    /// Squad members on the field, by index into the squad.
    pub fn deployed(&self) -> impl Iterator<Item = usize> + '_ {
        self.deploys.deployed()
    }

    /// Squad members whose bars on the field were found, so their skills
    /// are being followed, each with where its bars are in the frame.
    pub fn followed(&self) -> impl Iterator<Item = (usize, (usize, usize))> + '_ {
        self.skills.followed()
    }

    /// A skill seems to have started or ended, and the next reading of the
    /// operators decides.
    pub fn skill_changing(&self) -> bool {
        self.skills.changing()
    }

    /// Tells where the app's own panel is in the picture, if it shows:
    /// what's under it can't be read.
    pub fn cover(&mut self, cover: Option<Rect>) {
        self.skills.cover(cover);
    }

    /// An operator was placed a moment ago and its bars still haven't
    /// shown: the panel should go until they're found, in case they're
    /// under it.
    pub fn looking(&self) -> bool {
        self.skills.looking()
    }

    /// Squad members on the field whose skills can't be seen, by index:
    /// their bars were never found (they'd have to be placed again), or are
    /// under the panel now.
    pub fn unseen(&self) -> impl Iterator<Item = usize> + '_ {
        self.skills.unseen()
    }

    /// The followed members, each with the room its bars take up in the
    /// frame.
    pub fn places(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        self.skills.places()
    }

    /// How many of the followed members' bars showed when the operators
    /// were last read.
    pub fn in_sight(&self) -> usize {
        self.skills.in_sight()
    }
}

/// Debounces HUD readings and turns them into pause and speed events.
///
/// It starts from the tracker's own starting point (running at 1x, as
/// `Battle::new` does), so the first events bring the tracker in line with
/// the screen.
#[derive(Debug)]
pub struct Clock {
    state: Option<HudState>,
    pending: Option<(HudState, u32)>,
    running: bool,
    speed: f64,
}

impl Default for Clock {
    fn default() -> Self {
        Self { state: None, pending: None, running: true, speed: 1.0 }
    }
}

impl Clock {
    pub fn update(&mut self, seen: HudState) -> Vec<BattleEvent> {
        if self.state == Some(seen) {
            self.pending = None;
            return Vec::new();
        }
        let count = match self.pending {
            Some((s, n)) if s == seen => n + 1,
            _ => 1,
        };
        if count < CONFIRM_FRAMES {
            self.pending = Some((seen, count));
            return Vec::new();
        }
        self.pending = None;
        self.state = Some(seen);
        let mut events = Vec::new();
        match seen.clock_speed() {
            None => {
                if self.running {
                    self.running = false;
                    events.push(BattleEvent::Paused);
                }
            }
            Some(speed) => {
                if !self.running {
                    self.running = true;
                    events.push(BattleEvent::Resumed);
                }
                if speed != self.speed {
                    self.speed = speed;
                    events.push(BattleEvent::SpeedChanged { speed });
                }
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use dps_core::{Battle, Enemy, OperatorSetup};

    use super::*;
    use crate::hud::{Speed, SELECT_SPEED};
    use crate::testing::{avatar, battle_screen as draw, squad, Bars, Hud, Spec};

    fn feed(clock: &mut Clock, states: &[HudState]) -> Vec<BattleEvent> {
        states.iter().flat_map(|&s| clock.update(s)).collect()
    }

    #[test]
    fn a_change_needs_two_frames() {
        let mut c = Clock::default();
        let x2 = HudState::Running(Speed::X2);
        assert!(c.update(x2).is_empty());
        assert_eq!(c.update(x2), vec![BattleEvent::SpeedChanged { speed: 2.0 }]);
        // One stray frame is ignored.
        assert!(c.update(HudState::Selecting).is_empty());
        assert!(c.update(x2).is_empty());
        assert_eq!(c.state, Some(x2));
    }

    #[test]
    fn selecting_slows_and_pausing_stops_the_clock() {
        let mut c = Clock::default();
        let x1 = HudState::Running(Speed::X1);
        assert!(feed(&mut c, &[x1, x1]).is_empty()); // already 1x
        assert_eq!(
            feed(&mut c, &[HudState::Selecting, HudState::Selecting]),
            vec![BattleEvent::SpeedChanged { speed: SELECT_SPEED }]
        );
        assert_eq!(feed(&mut c, &[HudState::Paused, HudState::Paused]), vec![BattleEvent::Paused]);
        // Leaving the battle screen while paused changes nothing.
        assert!(feed(&mut c, &[HudState::Absent, HudState::Absent]).is_empty());
        assert_eq!(
            feed(&mut c, &[x1, x1]),
            vec![BattleEvent::Resumed, BattleEvent::SpeedChanged { speed: 1.0 }]
        );
    }

    #[test]
    fn starting_off_the_battle_screen_stops_the_clock() {
        let mut c = Clock::default();
        assert_eq!(feed(&mut c, &[HudState::Absent, HudState::Absent]), vec![BattleEvent::Paused]);
        let x2 = HudState::Running(Speed::X2);
        assert_eq!(feed(&mut c, &[x2, x2]), vec![BattleEvent::Resumed, BattleEvent::SpeedChanged { speed: 2.0 }]);
    }

    /// Plays a short drawn battle through a reader and a battle tracker:
    /// squad member "a" is placed, uses its skill and is retreated, next to
    /// a unit that isn't in the squad. Each drawn frame is fed `repeat`
    /// times, with operators read on every `repeat`th frame.
    fn play_battle(repeat: usize) -> (Vec<String>, Battle) {
        use Hud::{Running, Selecting};
        use Spec::{Card, Cooldown};
        let (a, b, s) = (avatar(1), avatar(2), avatar(3));
        let mut reader = Reader::with_squad(squad(&[("a", &a), ("b", &b)])).operators_every(repeat as u32);
        let setup = |id: &str| OperatorSetup { id: id.into(), ..OperatorSetup::default() };
        let mut battle = Battle::new(Enemy { def: 0.0, res: 0.0 }, vec![setup("a"), setup("b")]);

        let all = [Card(&s, 3), Card(&b, 2), Card(&a, 1)];
        let placed = [Card(&s, 3), Card(&b, 2)];
        let cooling = [Card(&s, 3), Card(&b, 2), Cooldown(&a, 1)];
        let other = (400, 300, false, 0.4);
        let own = |running: bool, fill: f64| (800, 520, running, fill);
        // What shows, and for how many frames.
        type Step<'a> = (Hud, &'a [Spec<'a>], Vec<Bars>, usize);
        let steps: Vec<Step> = vec![
            (Running, &all, vec![other], 8),
            // a is dragged onto the field and placed.
            (Selecting, &all, vec![other], 3),
            (Running, &placed, vec![other, own(false, 0.0)], 8),
            // Its skill fills up, the player taps it, and it runs out.
            (Running, &placed, vec![other, own(false, 1.0)], 4),
            (Selecting, &placed, vec![other, own(false, 1.0)], 3),
            (Running, &placed, vec![other, own(true, 1.0)], 4),
            (Running, &placed, vec![other, own(true, 0.4)], 4),
            (Running, &placed, vec![other, own(false, 0.0)], 4),
            // The player taps it again and retreats it.
            (Selecting, &placed, vec![other, own(false, 0.1)], 3),
            (Running, &cooling, vec![other], 8),
        ];

        let mut seen = Vec::new();
        for (hud, cards, bars, frames) in steps {
            let px = draw(hud, cards, &bars);
            let frame = Frame::packed(1920, 1080, &px).unwrap();
            for _ in 0..frames * repeat {
                for event in reader.read(&frame) {
                    battle.apply(event.clone()).expect("the tracker takes every event");
                    seen.push(match event {
                        BattleEvent::Deployed { op } => format!("deployed {op}"),
                        BattleEvent::Retreated { op } => format!("retreated {op}"),
                        BattleEvent::SkillStarted { op } => format!("skill on {op}"),
                        BattleEvent::SkillEnded { op } => format!("skill off {op}"),
                        BattleEvent::SpeedChanged { speed } => format!("speed {speed}"),
                        other => format!("{other:?}"),
                    });
                }
                battle.tick(0.1 / repeat as f64);
            }
        }
        (seen, battle)
    }

    const DRAWN_BATTLE: [&str; 10] = [
        "speed 0.2",
        "speed 1",
        "deployed a",
        "speed 0.2",
        "speed 1",
        "skill on a",
        "skill off a",
        "speed 0.2",
        "speed 1",
        "retreated a",
    ];

    #[test]
    fn a_drawn_battle_reads_from_placing_to_retreating() {
        let (seen, battle) = play_battle(1);
        assert_eq!(seen, DRAWN_BATTLE);
        let snapshot = battle.snapshot();
        let a = &snapshot.operators[0];
        assert!(!a.deployed && !a.skill_active);
        assert!(a.time_skill > 0.3 && a.time_deployed > a.time_skill, "{a:?}");
        assert_eq!(snapshot.operators[1].time_deployed, 0.0);
    }

    #[test]
    fn a_pointer_over_the_leftmost_card_doesnt_place_its_operator() {
        use Spec::Card;
        let (a, b, s) = (avatar(1), avatar(2), avatar(3));
        let mut reader = Reader::with_squad(squad(&[("a", &a), ("b", &b)]));
        let cards = [Card(&a, 1), Card(&b, 2), Card(&s, 3)];
        let clean = draw(Hud::Running, &cards, &[]);
        // The same screen with a mouse pointer over the two boxes of a's
        // card, the leftmost: it's no longer found by them.
        let mut pointed = clean.clone();
        for y in 1080 - 167 - 8..1080 - 167 + 46 {
            for x in 1920 - 480 + 30..1920 - 480 + 130 {
                pointed[(y * 1920 + x) * 4..][..3].copy_from_slice(&[236, 236, 240]);
            }
        }
        for (px, frames) in [(&clean, 6), (&pointed, 10), (&clean, 6)] {
            let frame = Frame::packed(1920, 1080, px).unwrap();
            for _ in 0..frames {
                assert_eq!(reader.read(&frame), Vec::new());
            }
        }
        assert_eq!(reader.deployed().count(), 0);
    }

    #[test]
    fn a_window_resized_in_a_battle_keeps_its_operators_skills() {
        use Spec::Card;
        let (a, b, s) = (avatar(1), avatar(2), avatar(3));
        let mut reader = Reader::with_squad(squad(&[("a", &a), ("b", &b)]));
        let all = [Card(&s, 3), Card(&b, 2), Card(&a, 1)];
        let placed = [Card(&s, 3), Card(&b, 2)];
        let own = |running: bool, fill: f64| [(800usize, 520usize, running, fill)];
        let mut events = Vec::new();
        let mut show = |px: &[u8], height: usize, frames: usize| {
            let frame = Frame::packed(1920, height, px).unwrap();
            for _ in 0..frames {
                events.extend(reader.read(&frame));
            }
        };
        show(&draw(Hud::Running, &all, &[]), 1080, 8);
        show(&draw(Hud::Selecting, &all, &[]), 1080, 3);
        show(&draw(Hud::Running, &placed, &own(false, 0.5)), 1080, 8);

        // The window grows taller: the same game, now with 60 black rows
        // above it and below it, so everything sits 60 rows lower.
        let taller = |px: Vec<u8>| -> Vec<u8> {
            let bar = [0u8, 0, 0, 255].repeat(1920 * 60);
            [bar.clone(), px, bar].concat()
        };
        show(&taller(draw(Hud::Running, &placed, &own(true, 1.0))), 1200, 4);
        show(&taller(draw(Hud::Running, &placed, &own(false, 0.0))), 1200, 4);
        let of_a: Vec<String> = events
            .iter()
            .filter_map(|event| match event {
                BattleEvent::Deployed { op } => Some(format!("deployed {op}")),
                BattleEvent::Retreated { op } => Some(format!("retreated {op}")),
                BattleEvent::SkillStarted { op } => Some(format!("skill on {op}")),
                BattleEvent::SkillEnded { op } => Some(format!("skill off {op}")),
                BattleEvent::SkillLost { op } => Some(format!("skill lost {op}")),
                BattleEvent::SkillFound { op } => Some(format!("skill found {op}")),
                _ => None,
            })
            .collect();
        assert_eq!(of_a, ["deployed a", "skill on a", "skill off a"]);
    }

    #[test]
    fn operators_can_be_read_on_every_third_frame() {
        let (seen, _) = play_battle(3);
        assert_eq!(seen, DRAWN_BATTLE);
    }
}
