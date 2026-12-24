//! A battle followed live: screen frames in, the tracker's numbers out.
//!
//! [`Live`] puts the screen reader and the battle tracker together. Give it
//! every captured frame with the time it was taken; it reads the frame,
//! passes what changed to the tracker, and counts the time since the frame
//! before. When a battle has been off the screen for a while and one shows
//! again, it's a new battle and the numbers start over, unless the operators
//! that were on the field are still standing where they stood.

use dps_core::{Battle, BattleEvent, BattleSnapshot, Enemy, OperatorSetup};

use crate::frame::{Frame, Rect};
use crate::hud::HudState;
use crate::reader::Reader;
use crate::squad::Squad;

/// The least time between two readings of the operators, in seconds. Their
/// changes are counted in readings, which suits about ten a second, however
/// many frames come in.
pub const OPERATOR_STEP: f64 = 0.09;

/// The same while a skill seems to have started or ended: looking again
/// sooner shows it sooner. Once after each reading at the usual pace, and
/// not at once: a spark or a flicker is gone by then.
pub const QUICK_STEP: f64 = 0.06;

/// The most time one frame can add to the battle, in seconds. After a longer
/// break (the capture stalled, the window was hidden) what happened in
/// between isn't known, so it isn't counted.
pub const LONGEST_STEP: f64 = 2.0;

/// With no battle on screen for this many seconds, the next one to show may
/// be a new battle. Shorter breaks (a boss's entrance, a line of story)
/// belong to the battle around them.
pub const NEW_BATTLE_AFTER: f64 = 10.0;

/// After such a break with operators on the field, the deploy bar says
/// whether it's still the same battle: in a new one their cards are all
/// back in it. If some are still out after this many readings of the bar,
/// it's the same battle, and the player only looked at something else for
/// a while.
pub const SAME_BATTLE_READINGS: u32 = 10;

/// A battle that has been off the screen this long, in seconds, is over as
/// far as starting the numbers by hand goes. Shorter gaps happen inside a
/// battle.
pub const OVER_AFTER: f64 = 3.0;

/// How far past its edges the panel over the game counts as hiding the
/// picture, in pixels: a picture made smaller smears them.
const SMEAR: f64 = 3.0;

pub struct Live {
    squad: Squad,
    setups: Vec<OperatorSetup>,
    enemy: Enemy,
    reader: Reader,
    battle: Battle,
    /// When the last frame came, on the caller's clock.
    last_frame: Option<f64>,
    /// When the operators were last read.
    last_operators: Option<f64>,
    /// That reading came sooner than usual.
    quick: bool,
    /// Since when no battle has been on screen, once one was.
    away_since: Option<f64>,
    /// This battle has shown on screen.
    begun: bool,
    /// A battle is back after a long break and it isn't known yet whether
    /// it's the same one: the readings of the deploy bar since, and who
    /// was on the field before the break.
    returning: Option<(u32, Vec<usize>)>,
    battles: u32,
    refused: u32,
    /// Where the app's own panel lies over the picture: see
    /// [`Live::set_cover`].
    cover: Option<[f64; 4]>,
    /// The size of the last frame.
    size: (usize, usize),
}

impl Live {
    /// `squad` holds the avatars the operators are recognised by, and
    /// `setups` what the tracker needs to count their damage; the two go
    /// together by operator id.
    pub fn new(squad: Squad, setups: Vec<OperatorSetup>, enemy: Enemy) -> Self {
        let reader = Reader::with_squad(squad.clone());
        let battle = Battle::new(enemy, setups.clone());
        Self {
            squad,
            setups,
            enemy,
            reader,
            battle,
            last_frame: None,
            last_operators: None,
            quick: false,
            away_since: None,
            begun: false,
            returning: None,
            battles: 0,
            refused: 0,
            cover: None,
            size: (0, 0),
        }
    }

    /// Tells where the app's own panel lies over the frames from here on, if
    /// it does (on a phone, where the capture sees it): left, top, right and
    /// bottom, in parts of their width and height. Nothing is read under it.
    pub fn set_cover(&mut self, cover: Option<[f64; 4]>) {
        self.cover = cover;
    }

    fn cover_in(&self, frame: &Frame) -> Option<Rect> {
        let [left, top, right, bottom] = self.cover?;
        let (w, h) = (frame.width() as f64, frame.height() as f64);
        let (x0, y0) = ((left * w - SMEAR).clamp(0.0, w).floor(), (top * h - SMEAR).clamp(0.0, h).floor());
        let (x1, y1) = ((right * w + SMEAR).clamp(0.0, w).ceil(), (bottom * h + SMEAR).clamp(0.0, h).ceil());
        (x1 > x0 && y1 > y0).then(|| Rect { x: x0 as usize, y: y0 as usize, w: (x1 - x0) as usize, h: (y1 - y0) as usize })
    }

    /// Takes one frame, captured at `seconds` on any steady clock, and
    /// returns what it shows changing.
    pub fn frame(&mut self, frame: &Frame, seconds: f64) -> Vec<BattleEvent> {
        let mut step = self.last_frame.map_or(0.0, |t| (seconds - t).clamp(0.0, LONGEST_STEP));
        // No frames at all for a long time (the window was hidden) is a
        // long time away as well: the battle may have changed meanwhile.
        if let Some(last) = self.last_frame.filter(|&t| self.begun && seconds - t >= NEW_BATTLE_AFTER) {
            self.away_since.get_or_insert(last);
        }
        self.last_frame = Some(seconds);
        let wait = if self.reader.skill_changing() && !self.quick { QUICK_STEP } else { OPERATOR_STEP };
        let since = self.last_operators.map(|t| seconds - t);
        let operators = since.is_none_or(|gone| !(0.0..wait).contains(&gone));
        if operators {
            self.quick = since.is_some_and(|gone| (0.0..OPERATOR_STEP).contains(&gone));
            self.last_operators = Some(seconds);
        }
        self.size = (frame.width(), frame.height());
        self.reader.cover(self.cover_in(frame));
        let mut events = self.reader.read_with(frame, operators);

        let on_screen = |reader: &Reader| !matches!(reader.state(), None | Some(HudState::Absent));
        let mut new_battle = false;
        if on_screen(&self.reader) {
            if self.away_since.take().is_some_and(|t| seconds - t >= NEW_BATTLE_AFTER) {
                // A battle again after a long time without one. With
                // operators on the field it may be the one from before:
                // the deploy bar will tell. With nobody on it there's
                // nothing to tell by, and little to lose.
                let on_field: Vec<usize> = self.reader.deployed().collect();
                if on_field.is_empty() {
                    new_battle = true;
                } else {
                    self.returning = Some((0, on_field));
                }
            }
        } else if self.begun && self.away_since.is_none() {
            self.away_since = Some(seconds);
        }
        if self.reader.bar().is_some() {
            if let Some((readings, on_field)) = self.returning.take() {
                let still_out = self.reader.deployed().any(|member| on_field.contains(&member));
                if !still_out {
                    // Everyone who was on the field is back in the bar: a
                    // new battle, whoever has been placed in it since.
                    new_battle = true;
                } else if readings + 1 < SAME_BATTLE_READINGS {
                    self.returning = Some((readings + 1, on_field));
                }
                // Otherwise some are still out: the same battle.
            }
        }
        if new_battle {
            // This frame is the first of the new battle.
            self.start_over();
            self.last_operators = Some(seconds);
            self.reader.cover(self.cover_in(frame));
            events = self.reader.read_with(frame, true);
            step = 0.0;
        }
        if on_screen(&self.reader) && !self.begun {
            self.begun = true;
            self.battles += 1;
        }

        // What a frame shows already held since the frame before: the
        // changes go in first, then the time.
        for event in &events {
            if self.battle.apply(event.clone()).is_err() {
                self.refused += 1;
            }
        }
        self.battle.tick(step);
        events
    }

    /// Forgets the battle so far: the next frames are a battle from its
    /// start.
    pub fn start_over(&mut self) {
        self.reader = Reader::with_squad(self.squad.clone());
        self.battle = Battle::new(self.enemy, self.setups.clone());
        self.away_since = None;
        self.begun = false;
        self.returning = None;
    }

    /// Starts the numbers over by hand. With a battle on screen only the
    /// numbers go back to zero: who is on the field and whose skill is on
    /// stays known, and goes on counting. Between battles (none on screen
    /// for [`OVER_AFTER`] seconds) everything starts afresh.
    pub fn count_afresh(&mut self) {
        // The buttons also go for a moment inside a battle (a boss's
        // entrance, a card being placed): only a longer gap is "between".
        let over = match (self.away_since, self.last_frame) {
            (Some(since), Some(now)) => now - since >= OVER_AFTER,
            _ => !self.begun,
        };
        if over {
            self.start_over();
        } else {
            self.battle.clear_numbers();
        }
    }

    /// Counts the damage against another enemy from here on, in this battle
    /// and the ones after it. `setups` are the squad's profiles for it: how
    /// many enemies an attack is counted on is part of those.
    pub fn set_enemy(&mut self, enemy: Enemy, setups: &[OperatorSetup]) {
        for own in &mut self.setups {
            if let Some(setup) = setups.iter().find(|setup| setup.id == own.id) {
                *own = setup.clone();
            }
        }
        self.battle.set_setups(setups);
        self.enemy = enemy;
        if self.battle.apply(BattleEvent::EnemyChanged { enemy }).is_err() {
            self.refused += 1;
        }
    }

    /// The numbers for the overlay.
    pub fn snapshot(&self) -> BattleSnapshot {
        self.battle.snapshot()
    }

    pub fn battle(&self) -> &Battle {
        &self.battle
    }

    pub fn reader(&self) -> &Reader {
        &self.reader
    }

    /// An operator was placed a moment ago and its bars still haven't
    /// shown: the panel should go until they're found, in case they're
    /// under it.
    pub fn looking(&self) -> bool {
        self.reader.looking()
    }

    /// The operators on the field whose skills can't be seen, by id: their
    /// bars were never found, or are under the panel now.
    pub fn unseen(&self) -> Vec<String> {
        self.reader.unseen().map(|member| self.squad.id(member).to_string()).collect()
    }

    /// The operators whose bars are followed, by id, each with where its
    /// bars are in the last frame: left, top, right and bottom, in parts of
    /// its width and height.
    pub fn bars(&self) -> Vec<(String, [f64; 4])> {
        let (w, h) = (self.size.0.max(1) as f64, self.size.1.max(1) as f64);
        let part = |r: Rect| [r.x as f64 / w, r.y as f64 / h, (r.x + r.w) as f64 / w, (r.y + r.h) as f64 / h];
        self.reader.places().map(|(member, place)| (self.squad.id(member).to_string(), part(place))).collect()
    }

    /// What the screen shows, once it's been seen on two frames: `None`
    /// before that.
    pub fn screen(&self) -> Option<HudState> {
        self.reader.state()
    }

    /// How many battles have shown on screen so far, this one included.
    pub fn battles(&self) -> u32 {
        self.battles
    }

    /// How many changes the tracker wouldn't take: there should be none.
    pub fn refused(&self) -> u32 {
        self.refused
    }
}

#[cfg(test)]
mod tests {
    use dps_core::AttackProfile;

    use super::*;
    use crate::testing::{avatar, battle_screen, squad, Bars, Hud, Spec};

    /// Member "a" deals 300 a second with its skill on; "b" is never
    /// placed.
    fn setups() -> Vec<OperatorSetup> {
        let hits = |atk: f64| AttackProfile { base_atk: atk, ..AttackProfile::default() };
        vec![
            OperatorSetup { id: "a".into(), normal: hits(100.0), skill: hits(300.0), ..OperatorSetup::default() },
            OperatorSetup { id: "b".into(), normal: hits(50.0), skill: hits(50.0), ..OperatorSetup::default() },
        ]
    }

    /// Shows drawn screens to a live session, `per_second` of them a second.
    struct Player {
        live: Live,
        clock: f64,
        per_second: usize,
        events: Vec<String>,
        avatars: [Vec<u8>; 3],
    }

    impl Player {
        fn new(per_second: usize) -> Self {
            let avatars = [avatar(1), avatar(2), avatar(3)];
            let live = Live::new(squad(&[("a", &avatars[0]), ("b", &avatars[1])]), setups(), Enemy { def: 0.0, res: 0.0 });
            Self { live, clock: 100.0, per_second, events: Vec::new(), avatars }
        }

        /// Shows one screen for `seconds`.
        fn show(&mut self, hud: Hud, cards: &[Spec], bars: &[Bars], seconds: f64) {
            let px = battle_screen(hud, cards, bars);
            let frame = Frame::packed(1920, 1080, &px).unwrap();
            for _ in 0..(seconds * self.per_second as f64).round() as usize {
                self.clock += 1.0 / self.per_second as f64;
                for event in self.live.frame(&frame, self.clock) {
                    self.events.push(match event {
                        BattleEvent::Deployed { op } => format!("deployed {op}"),
                        BattleEvent::Retreated { op } => format!("retreated {op}"),
                        BattleEvent::SkillStarted { op } => format!("skill on {op}"),
                        BattleEvent::SkillEnded { op } => format!("skill off {op}"),
                        BattleEvent::SpeedChanged { speed } => format!("speed {speed}"),
                        other => format!("{other:?}"),
                    });
                }
            }
        }

        /// A short battle: "a" is placed, uses its skill for about 2.4
        /// seconds, and is retreated.
        fn battle(&mut self) {
            use Hud::{Running, Selecting};
            use Spec::{Card, Cooldown};
            let [a, b, s] = self.avatars.clone();
            let all = [Card(&s, 3), Card(&b, 2), Card(&a, 1)];
            let placed = [Card(&s, 3), Card(&b, 2)];
            let cooling = [Card(&s, 3), Card(&b, 2), Cooldown(&a, 1)];
            let other = (400, 300, false, 0.4);
            let own = |running: bool, fill: f64| (800, 520, running, fill);
            self.show(Running, &all, &[other], 0.8);
            self.show(Selecting, &all, &[other], 0.3);
            self.show(Running, &placed, &[other, own(false, 0.0)], 0.8);
            self.show(Running, &placed, &[other, own(false, 1.0)], 0.4);
            self.show(Selecting, &placed, &[other, own(false, 1.0)], 0.3);
            self.show(Running, &placed, &[other, own(true, 1.0)], 0.4);
            self.show(Running, &placed, &[other, own(true, 0.4)], 2.0);
            self.show(Running, &placed, &[other, own(false, 0.0)], 0.4);
            self.show(Selecting, &placed, &[other, own(false, 0.1)], 0.3);
            self.show(Running, &cooling, &[other], 0.8);
        }
    }

    const BATTLE: [&str; 10] = [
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
    fn a_battle_adds_up() {
        let mut player = Player::new(10);
        player.battle();
        assert_eq!(player.events, BATTLE);
        assert_eq!((player.live.battles(), player.live.refused()), (1, 0));
        let snapshot = player.live.snapshot();
        let a = &snapshot.operators[0];
        assert!(!a.deployed && !a.skill_active);
        // The skill showed for 2.8 seconds; the first and last change each
        // took a frame to be sure of.
        assert!((a.time_skill - 2.4).abs() < 0.15, "{a:?}");
        assert!(a.time_deployed > a.time_skill + 1.0, "{a:?}");
        let expected = 300.0 * a.time_skill;
        assert!((a.total_damage - expected).abs() < 1e-6, "{a:?}");
        assert_eq!(snapshot.operators[1].total_damage, 0.0);
    }

    #[test]
    fn operators_are_read_ten_times_a_second_however_many_frames_come() {
        let mut player = Player::new(30);
        player.battle();
        assert_eq!(player.events, BATTLE);
        let a = &player.live.snapshot().operators[0];
        assert!((a.time_skill - 2.4).abs() < 0.15, "{a:?}");
    }

    #[test]
    fn a_new_battle_starts_the_numbers_over() {
        let mut player = Player::new(10);
        player.battle();
        assert!(player.live.snapshot().operators[0].total_damage > 0.0);
        // The results screen and the menus, then the next battle.
        player.show(Hud::Away, &[], &[], NEW_BATTLE_AFTER + 2.0);
        assert_eq!(player.live.battles(), 1);
        assert!(player.live.snapshot().operators[0].total_damage > 0.0, "kept until the next battle shows");
        player.events.clear();
        player.battle();
        assert_eq!(player.live.battles(), 2);
        assert_eq!(player.events, BATTLE);
        let a = &player.live.snapshot().operators[0];
        assert!((a.time_skill - 2.4).abs() < 0.15, "{a:?}");
    }

    /// "a" placed and on the field with its bars showing, in a battle that
    /// has run for a few seconds.
    fn with_a_on_the_field(player: &mut Player) -> f64 {
        let [a, b, s] = player.avatars.clone();
        let all = [Spec::Card(&s, 3), Spec::Card(&b, 2), Spec::Card(&a, 1)];
        let placed = [Spec::Card(&s, 3), Spec::Card(&b, 2)];
        player.show(Hud::Running, &all, &[], 0.8);
        player.show(Hud::Selecting, &all, &[], 0.3);
        player.show(Hud::Running, &placed, &[OWN], 2.0);
        let a = &player.live.snapshot().operators[0];
        assert!(a.deployed && a.time_deployed > 0.0, "{a:?}");
        a.time_deployed
    }

    /// Where "a" stands in these tests, its skill charging.
    const OWN: Bars = (800, 520, false, 0.3);

    #[test]
    fn after_a_long_break_the_same_operators_bars_mean_the_same_battle() {
        let mut player = Player::new(10);
        let before = with_a_on_the_field(&mut player);
        let [_, b, s] = player.avatars.clone();
        let placed = [Spec::Card(&s, 3), Spec::Card(&b, 2)];
        // The player looks at something else for a while, then comes back.
        player.show(Hud::Away, &[], &[], NEW_BATTLE_AFTER + 5.0);
        player.show(Hud::Running, &placed, &[OWN], 3.0);
        assert_eq!(player.live.battles(), 1);
        let a = &player.live.snapshot().operators[0];
        assert!(a.deployed, "{a:?}");
        // What was counted is kept, and the three seconds back are added.
        assert!((a.time_deployed - before - 3.0).abs() < 0.45, "{before} -> {a:?}");
        assert_eq!(player.live.refused(), 0);
    }

    #[test]
    fn after_a_long_break_a_field_without_them_means_a_new_battle() {
        let mut player = Player::new(10);
        with_a_on_the_field(&mut player);
        let [a, b, s] = player.avatars.clone();
        let all = [Spec::Card(&s, 3), Spec::Card(&b, 2), Spec::Card(&a, 1)];
        // The stage ends with "a" still on the field; the next one starts.
        player.show(Hud::Away, &[], &[], NEW_BATTLE_AFTER + 5.0);
        player.show(Hud::Running, &all, &[], 2.5);
        assert_eq!(player.live.battles(), 2);
        let snapshot = player.live.snapshot();
        let a = &snapshot.operators[0];
        assert!(!a.deployed && a.total_damage == 0.0 && a.time_deployed == 0.0, "{a:?}");
        // The new battle's clock started when it was known to be new.
        assert!(snapshot.game_time < 2.5, "{snapshot:?}");
    }

    #[test]
    fn after_a_long_break_unfollowed_operators_are_told_by_their_cards() {
        let avatars = [avatar(1), avatar(2), avatar(3)];
        let [a, b, s] = &avatars;
        let all = [Spec::Card(s, 3), Spec::Card(b, 2), Spec::Card(a, 1)];
        let placed = [Spec::Card(s, 3), Spec::Card(b, 2)];
        // "a" is placed but its bars never show, so nothing is followed.
        let place = |player: &mut Player| {
            player.show(Hud::Running, &all, &[], 0.8);
            player.show(Hud::Selecting, &all, &[], 0.3);
            player.show(Hud::Running, &placed, &[], 2.0);
            assert!(player.live.snapshot().operators[0].deployed);
            assert_eq!(player.live.reader().followed().count(), 0);
            player.show(Hud::Away, &[], &[], NEW_BATTLE_AFTER + 5.0);
        };
        // Its card is still out of the bar: the same battle.
        let mut player = Player::new(10);
        place(&mut player);
        player.show(Hud::Running, &placed, &[], 3.0);
        assert_eq!(player.live.battles(), 1);
        assert!(player.live.snapshot().operators[0].time_deployed > 4.0);
        // Its card is back in the bar: a new one.
        let mut player = Player::new(10);
        place(&mut player);
        player.show(Hud::Running, &all, &[], 3.0);
        assert_eq!(player.live.battles(), 2);
        assert_eq!(player.live.snapshot().operators[0].time_deployed, 0.0);
    }

    #[test]
    fn counting_afresh_in_a_battle_keeps_who_is_on_the_field() {
        let mut player = Player::new(10);
        with_a_on_the_field(&mut player);
        let [_, b, s] = player.avatars.clone();
        let placed = [Spec::Card(&s, 3), Spec::Card(&b, 2)];
        player.live.count_afresh();
        let a = &player.live.snapshot().operators[0];
        assert!(a.deployed && a.total_damage == 0.0 && a.time_deployed == 0.0, "{a:?}");
        // It goes on counting, and its skill is still followed.
        player.show(Hud::Running, &placed, &[(800, 520, true, 0.8)], 2.0);
        let a = &player.live.snapshot().operators[0];
        assert!(a.skill_active && a.total_damage > 300.0, "{a:?}");
        assert_eq!((player.live.battles(), player.live.refused()), (1, 0));
    }

    #[test]
    fn counting_afresh_between_battles_forgets_the_last_one() {
        let mut player = Player::new(10);
        with_a_on_the_field(&mut player);
        player.show(Hud::Away, &[], &[], OVER_AFTER + 1.0);
        player.live.count_afresh();
        let a = &player.live.snapshot().operators[0];
        assert!(!a.deployed && a.total_damage == 0.0, "{a:?}");
    }

    #[test]
    fn counting_afresh_in_a_short_gap_keeps_who_is_on_the_field() {
        let mut player = Player::new(10);
        with_a_on_the_field(&mut player);
        // A boss's entrance: the buttons are gone for a second.
        player.show(Hud::Away, &[], &[], 1.0);
        player.live.count_afresh();
        let a = &player.live.snapshot().operators[0];
        assert!(a.deployed && a.total_damage == 0.0, "{a:?}");
    }

    #[test]
    fn a_new_battle_is_known_even_if_someone_is_placed_right_away() {
        let mut player = Player::new(10);
        with_a_on_the_field(&mut player);
        let [a, b, s] = player.avatars.clone();
        let all = [Spec::Card(&s, 3), Spec::Card(&b, 2), Spec::Card(&a, 1)];
        let b_placed = [Spec::Card(&s, 3), Spec::Card(&a, 1)];
        player.show(Hud::Away, &[], &[], NEW_BATTLE_AFTER + 5.0);
        // The next stage: "a" is back in the bar, and "b" goes out at once,
        // onto the tile where "a" stood.
        player.show(Hud::Running, &all, &[], 0.25);
        player.show(Hud::Selecting, &all, &[], 0.3);
        player.show(Hud::Running, &b_placed, &[OWN], 3.0);
        assert_eq!(player.live.battles(), 2);
        let snapshot = player.live.snapshot();
        assert_eq!(snapshot.operators[0].time_deployed, 0.0, "{snapshot:?}");
    }

    #[test]
    fn a_long_time_without_any_frames_is_a_long_break_too() {
        let mut player = Player::new(10);
        with_a_on_the_field(&mut player);
        let [a, b, s] = player.avatars.clone();
        let all = [Spec::Card(&s, 3), Spec::Card(&b, 2), Spec::Card(&a, 1)];
        // The window is hidden for minutes; a new stage is on when it's back.
        player.clock += 300.0;
        player.show(Hud::Running, &all, &[], 3.0);
        assert_eq!(player.live.battles(), 2);
        let a = &player.live.snapshot().operators[0];
        assert!(!a.deployed && a.total_damage == 0.0, "{a:?}");
    }

    #[test]
    fn a_frame_takes_its_changes_before_its_time() {
        // Five frames a second, so one frame's time is easy to see.
        let mut player = Player::new(5);
        with_a_on_the_field(&mut player);
        let [_, b, s] = player.avatars.clone();
        let placed = [Spec::Card(&s, 3), Spec::Card(&b, 2)];
        let before = player.live.snapshot().operators[0].time_deployed;
        // The battle goes off the screen. The first frame without it isn't
        // sure yet and counts; from the second on the clock has stopped,
        // that frame's own time included.
        player.show(Hud::Away, &placed, &[OWN], 2.0);
        let after = player.live.snapshot().operators[0].time_deployed;
        assert!((after - before - 0.2).abs() < 1e-9, "{before} -> {after}");
    }

    #[test]
    fn a_break_ends_when_the_battle_is_back() {
        let mut player = Player::new(10);
        let before = with_a_on_the_field(&mut player);
        let [a, b, s] = player.avatars.clone();
        let cooling = [Spec::Card(&s, 3), Spec::Card(&b, 2), Spec::Cooldown(&a, 1)];
        // Four seconds off the screen, then more than NEW_BATTLE_AFTER of
        // play in all: the break was over long ago, and "a" leaving the
        // field doesn't make it a new battle.
        player.show(Hud::Away, &[], &[], 4.0);
        player.show(Hud::Running, &cooling, &[], NEW_BATTLE_AFTER);
        assert_eq!(player.live.battles(), 1);
        assert!(player.live.snapshot().operators[0].time_deployed >= before);
    }

    #[test]
    fn the_field_is_read_ten_times_a_second_at_thirty_frames() {
        let mut player = Player::new(30);
        let [a, b, s] = player.avatars.clone();
        let all = [Spec::Card(&s, 3), Spec::Card(&b, 2), Spec::Card(&a, 1)];
        let px = battle_screen(Hud::Running, &all, &[]);
        let frame = Frame::packed(1920, 1080, &px).unwrap();
        let mut readings = 0;
        for _ in 0..90 {
            player.clock += 1.0 / 30.0;
            player.live.frame(&frame, player.clock);
            readings += usize::from(player.live.reader().bar().is_some());
        }
        assert_eq!(readings, 30);
    }

    #[test]
    fn a_short_break_belongs_to_the_battle() {
        let mut player = Player::new(10);
        player.battle();
        let before = player.live.snapshot().operators[0].total_damage;
        player.show(Hud::Away, &[], &[], 4.0);
        let [a, b, s] = player.avatars.clone();
        let cooling = [Spec::Card(&s, 3), Spec::Card(&b, 2), Spec::Cooldown(&a, 1)];
        player.show(Hud::Running, &cooling, &[(400, 300, false, 0.4)], 1.0);
        assert_eq!(player.live.battles(), 1);
        assert_eq!(player.live.snapshot().operators[0].total_damage, before);
    }

    #[test]
    fn another_enemy_counts_from_then_on_and_in_the_next_battle() {
        let mut player = Player::new(10);
        let [a, b, s] = player.avatars.clone();
        let all = [Spec::Card(&s, 3), Spec::Card(&b, 2), Spec::Card(&a, 1)];
        let placed = [Spec::Card(&s, 3), Spec::Card(&b, 2)];
        let own = [(800, 520, true, 0.9)];
        player.show(Hud::Running, &all, &[], 0.8);
        player.show(Hud::Selecting, &all, &[], 0.3);
        player.show(Hud::Running, &placed, &own, 1.0);
        let before = player.live.snapshot().operators[0].clone();
        assert!((before.live_dps - 300.0).abs() < 1e-9, "{before:?}");

        // 300 a hit against 40 DEF leaves 260.
        player.live.set_enemy(Enemy { def: 40.0, res: 0.0 }, &[]);
        player.show(Hud::Running, &placed, &own, 1.0);
        let after = player.live.snapshot().operators[0].clone();
        assert!((after.live_dps - 260.0).abs() < 1e-9, "{after:?}");
        let gained = after.total_damage - before.total_damage;
        assert!((gained - 260.0 * (after.time_deployed - before.time_deployed)).abs() < 1e-6, "{gained}");
        assert_eq!(player.live.refused(), 0);

        player.live.start_over();
        assert_eq!(player.live.snapshot().enemy, Enemy { def: 40.0, res: 0.0 });
    }

    #[test]
    fn a_long_gap_between_frames_isnt_all_counted() {
        let mut player = Player::new(10);
        let [a, b, s] = player.avatars.clone();
        let all = [Spec::Card(&s, 3), Spec::Card(&b, 2), Spec::Card(&a, 1)];
        let placed = [Spec::Card(&s, 3), Spec::Card(&b, 2)];
        player.show(Hud::Running, &all, &[], 0.8);
        player.show(Hud::Selecting, &all, &[], 0.3);
        player.show(Hud::Running, &placed, &[(800, 520, false, 0.0)], 1.0);
        let before = player.live.snapshot().operators[0].time_deployed;
        // The capture stalls for a minute.
        player.clock += 60.0;
        player.show(Hud::Running, &placed, &[(800, 520, false, 0.0)], 0.1);
        let after = player.live.snapshot().operators[0].time_deployed;
        assert!(after - before <= LONGEST_STEP + 1e-9, "{before} -> {after}");
        assert!(after - before >= LONGEST_STEP - 1e-9);
    }
}
