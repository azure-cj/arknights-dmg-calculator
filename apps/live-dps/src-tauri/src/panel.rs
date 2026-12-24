//! What the panel over the game shows on Android, ready to be drawn. (On PC
//! the panel is a page of its own: `ui/overlay.js`.)
//!
//! The capture sees the panel too, and reads nothing under it. So it's kept
//! small, has only as many lines as keep it off the operators' bars, says so
//! when it lies over one all the same, and goes for a moment when an
//! operator that was just placed can't be found.

use dps_capture::{Bars, Screen, Update};
use dps_core::OperatorSnapshot;
use serde::Serialize;

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Panel {
    /// Only over the game, which is always wider than it's tall: not over
    /// this app or the home screen.
    pub visible: bool,
    /// At the right edge, not the left.
    pub right: bool,
    /// The speed and the game's clock, or what's going on instead.
    pub state: String,
    /// `state` says that the panel hides an operator.
    pub warn: bool,
    /// The whole squad's damage: a second in a battle, in all after it.
    pub team: String,
    pub rows: Vec<Row>,
    pub note: String,
    /// The form the boss is counted in, if it has several: a tap on it
    /// switches to the next.
    pub form: String,
    /// How big it's drawn: 1 is medium.
    pub scale: f64,
}

/// What the player chose about the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub show: bool,
    pub right: bool,
    pub scale: f64,
    /// Only operators whose skill is on.
    pub only_skills: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self { show: true, right: false, scale: 1.0, only_skills: false }
    }
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Row {
    pub name: String,
    /// Damage a second while the skill is on, and the damage so far
    /// otherwise; with a question mark if the skill can't be seen.
    pub value: String,
    pub skill: bool,
    pub off: bool,
}

/// The most lines under the top bar: more would hide too much of the field.
pub const MOST_LINES: usize = 6;

/// How far the panel keeps from an operator's bars, in heights of its top
/// bar.
const CLEAR: f64 = 0.25;

/// Where the panel is on the phone's screen and how it's built, in the
/// screen's pixels, as the Kotlin side says it (`Panel.shape` in
/// `Panel.kt`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// The screen's width and height.
    pub screen: (f64, f64),
    pub left: f64,
    pub wide: f64,
    /// Its top and its height as it's drawn right now, if it is.
    pub drawn: Option<(f64, f64)>,
    /// How far down the player left its top, and how high and how low it
    /// may reach.
    pub down: f64,
    pub highest: f64,
    pub lowest: f64,
    /// How tall its parts are: the top bar, the space around the lines, one
    /// line, and the boss's form (nothing without one).
    pub bar: f64,
    pub gaps: f64,
    pub line: f64,
    pub form: f64,
}

impl Shape {
    /// How many numbers Kotlin hands over.
    pub const NUMBERS: usize = 13;

    /// From those numbers; `None` while it isn't known where the panel is.
    pub fn from_numbers(numbers: &[i32]) -> Option<Self> {
        let &[screen_w, screen_h, left, wide, top, tall, down, highest, lowest, bar, gaps, line, form] = numbers else {
            return None;
        };
        if screen_w <= 0 || screen_h <= 0 || left < 0 || wide <= 0 || bar <= 0 {
            return None;
        }
        let px = f64::from;
        Some(Self {
            screen: (px(screen_w), px(screen_h)),
            left: px(left),
            wide: px(wide),
            drawn: (tall > 0).then_some((px(top), px(tall))),
            down: px(down),
            highest: px(highest),
            lowest: px(lowest),
            bar: px(bar),
            gaps: px(gaps.max(0)),
            line: px(line.max(0)),
            form: px(form.max(0)),
        })
    }

    fn tall(&self, lines: usize) -> f64 {
        self.bar + if lines > 0 { self.gaps + lines as f64 * self.line } else { 0.0 } + self.form
    }

    /// Where its top is with this many lines: a panel left low moves up as
    /// it grows, not onto the deploy bar. As `Panel.place` in `Panel.kt`.
    fn top(&self, lines: usize) -> f64 {
        let lowest = self.highest.max(self.lowest - self.tall(lines));
        self.down.clamp(self.highest, lowest)
    }

    /// Left, top, right and bottom in parts of the screen's width and
    /// height.
    fn parts(&self, top: f64, tall: f64, around: f64) -> [f64; 4] {
        let (w, h) = self.screen;
        [(self.left - around) / w, (top - around) / h, (self.left + self.wide + around) / w, (top + tall + around) / h]
    }

    /// What it hides of the screen right now.
    pub fn cover(&self) -> Option<[f64; 4]> {
        self.drawn.map(|(top, tall)| self.parts(top, tall, 0.0))
    }

    /// The most lines it can have, up to `most`, and lie over none of the
    /// `bars`; and the bars it lies over even with none. With fewer lines
    /// it only gets smaller, so fewer are fine too.
    fn clear_of<'a>(&self, bars: &'a [Bars], most: usize) -> (usize, Vec<&'a Bars>) {
        let over = |lines: usize| {
            let [left, top, right, bottom] = self.parts(self.top(lines), self.tall(lines), CLEAR * self.bar);
            bars.iter().filter(move |b| b.left < right && left < b.right && b.top < bottom && top < b.bottom)
        };
        match (0..=most).rev().find(|&lines| over(lines).next().is_none()) {
            Some(lines) => (lines, Vec::new()),
            None => (0, over(0).collect()),
        }
    }
}

/// `form` is the name of the boss's form, empty without one. `room` is how
/// many lines fit between the game's corner buttons and its deploy bar, and
/// `shape` where the panel is, once that's known.
pub fn panel(update: &Update, look: Look, form: &str, room: usize, shape: Option<&Shape>) -> Panel {
    let battle = &update.battle;
    let running = update.screen == Screen::Battle;
    let in_battle = running || update.screen == Screen::Paused;
    let seen: Vec<&OperatorSnapshot> = battle.operators.iter().filter(|o| o.deployed || o.time_deployed > 0.0).collect();
    let wanted: Vec<&OperatorSnapshot> = seen.iter().copied().filter(|o| o.skill_active || !look.only_skills).collect();
    let no_battle = match update.screen {
        Screen::Looking => Some("Waiting for the stage to start"),
        Screen::Away => Some("No battle on screen"),
        _ => None,
    };
    // No more lines than keep it off the operators' bars, while there's a
    // battle for them to be in.
    let most = room.min(MOST_LINES);
    let (lines, hidden) = shape.filter(|_| in_battle).map_or((most, Vec::new()), |shape| shape.clear_of(&update.bars, most));
    // What's said between battles takes a line as well.
    let (kept, left_out) = fitting(&wanted, lines.saturating_sub(usize::from(no_battle.is_some())));
    let rows: Vec<Row> = kept
        .into_iter()
        .map(|o| Row {
            name: o.name.clone(),
            // Only a skill that's on counts; once the battle is over, what
            // it all came to.
            value: match (o.skill_active && in_battle, update.unseen.contains(&o.id)) {
                (true, _) => grouped(o.live_dps),
                (false, false) => short(o.total_damage),
                (false, true) if o.total_damage > 0.0 => format!("{}?", short(o.total_damage)),
                (false, true) => "?".into(),
            },
            skill: o.skill_active,
            off: !o.deployed,
        })
        .collect();
    let name = |bars: &Bars| battle.operators.iter().find(|o| o.id == bars.id).map_or("an operator", |o| o.name.as_str());
    let state = match (&hidden[..], update.screen) {
        ([one], _) => format!("Hides {}", name(one)),
        ([_, ..], _) => format!("Hides {} operators", hidden.len()),
        (_, Screen::Battle) => format!("{}×  {}", battle.speed, clock(battle.game_time)),
        (_, Screen::Paused) => format!("Paused  {}", clock(battle.game_time)),
        _ => "Live DPS".into(),
    };
    let note = match no_battle {
        Some(why) if left_out > 0 => format!("{why} · +{left_out}"),
        Some(why) => why.into(),
        _ if seen.is_empty() => "Place an operator".into(),
        _ if wanted.is_empty() => "No skill is on".into(),
        _ if left_out > 0 => format!("+{left_out} more in the app"),
        _ => String::new(),
    };
    Panel {
        // Not while an operator that was just placed is looked for: its bars
        // may be under here. Nothing is found while the game stands still.
        visible: look.show && update.screen != Screen::Hidden && update.width > update.height && !(update.looking && running),
        right: look.right,
        state,
        warn: !hidden.is_empty(),
        // The warning needs the whole bar.
        team: if !hidden.is_empty() {
            String::new()
        } else if in_battle {
            format!("{} /s", grouped(battle.team_live_dps))
        } else if seen.is_empty() {
            String::new()
        } else {
            short(battle.team_total_damage)
        },
        // With no line left for it, the top bar has to do.
        note: if rows.len() < lines { note } else { String::new() },
        rows,
        form: form.into(),
        scale: look.scale,
    }
}

/// The operators that fit in `room` lines, in squad order, and how many
/// don't. When they don't all fit, whoever has a skill on comes first, then
/// whoever is on the field, then whoever did the most; and one line goes to
/// saying how many are left out, unless it's the only one.
fn fitting<'a>(operators: &[&'a OperatorSnapshot], room: usize) -> (Vec<&'a OperatorSnapshot>, usize) {
    if operators.len() <= room {
        return (operators.to_vec(), 0);
    }
    if room == 0 {
        return (Vec::new(), operators.len());
    }
    let mut order: Vec<usize> = (0..operators.len()).collect();
    order.sort_by(|&a, &b| {
        let rank = |i: usize| (operators[i].skill_active, operators[i].deployed);
        rank(b).cmp(&rank(a)).then(operators[b].total_damage.total_cmp(&operators[a].total_damage))
    });
    order.truncate(room.saturating_sub(1).max(1));
    order.sort_unstable();
    let kept: Vec<_> = order.into_iter().map(|i| operators[i]).collect();
    let left_out = operators.len() - kept.len();
    (kept, left_out)
}

fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// 9,870 and 1,234,567.
fn grouped(value: f64) -> String {
    let digits = (value.max(0.0).round() as u64).to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// 9,870 then 12.3k then 1.23M: totals have to fit a narrow column.
fn short(value: f64) -> String {
    match value.round() {
        n if n < 10_000.0 => grouped(n),
        n if n < 999_950.0 => format!("{:.1}k", n / 1e3),
        n => format!("{:.2}M", n / 1e6),
    }
}

#[cfg(test)]
mod tests {
    use dps_core::{AttackProfile, Battle, BattleEvent, Enemy, OperatorSetup};

    use super::*;

    fn update(screen: Screen) -> Update {
        let hits = |atk: f64| AttackProfile { base_atk: atk, ..AttackProfile::default() };
        let setup = |id: &str, name: &str| OperatorSetup {
            id: id.into(),
            name: name.into(),
            normal: hits(1000.0),
            skill: hits(3000.0),
            ..OperatorSetup::default()
        };
        let mut battle = Battle::new(Enemy { def: 0.0, res: 0.0 }, vec![setup("a", "Amiya"), setup("b", "Blaze"), setup("c", "Ceylon")]);
        for op in ["a", "b"] {
            battle.apply(BattleEvent::Deployed { op: op.into() }).unwrap();
        }
        battle.apply(BattleEvent::SkillStarted { op: "a".into() }).unwrap();
        battle.apply(BattleEvent::SpeedChanged { speed: 2.0 }).unwrap();
        battle.tick(33.0);
        battle.apply(BattleEvent::Retreated { op: "b".into() }).unwrap();
        Update {
            screen,
            battle: battle.snapshot(),
            battles: 1,
            width: 1920,
            height: 864,
            scale: Some(0.8),
            pictures_per_second: 30.0,
            window: None,
            looking: false,
            bars: Vec::new(),
            unseen: Vec::new(),
        }
    }

    fn row(name: &str, value: &str, skill: bool, off: bool) -> Row {
        Row { name: name.into(), value: value.into(), skill, off }
    }

    /// A phone 2400 by 1080 with the panel at its left edge, 430 wide, its
    /// top left at 205 down: a top bar of 74, lines of 40 with 16 around
    /// them, between 184 and 864.
    fn shape() -> Shape {
        Shape::from_numbers(&[2400, 1080, 21, 430, 205, 250, 205, 184, 864, 74, 16, 40, 0]).unwrap()
    }

    /// An operator's bars with their left end at (`x`, `y`) on that phone.
    fn bars(id: &str, x: f64, y: f64) -> Bars {
        Bars { id: id.into(), left: x / 2400.0, top: y / 1080.0, right: (x + 140.0) / 2400.0, bottom: (y + 15.0) / 1080.0 }
    }

    #[test]
    fn a_battle_shows_its_clock_and_whoever_was_placed() {
        let p = panel(&update(Screen::Battle), Look::default(), "", 12, None);
        assert!(p.visible && !p.right && !p.warn);
        assert_eq!((p.state.as_str(), p.team.as_str(), p.note.as_str()), ("2×  1:06", "3,000 /s", ""));
        // A second while the skill is on, the damage so far without one.
        assert_eq!(p.rows, [row("Amiya", "3,000", true, false), row("Blaze", "0", false, true)]);
    }

    #[test]
    fn after_the_battle_the_total_stays() {
        let p = panel(&update(Screen::Away), Look { right: true, ..Look::default() }, "", 12, None);
        assert!(p.visible && p.right);
        assert_eq!((p.state.as_str(), p.team.as_str(), p.note.as_str()), ("Live DPS", "198.0k", "No battle on screen"));
        assert_eq!(p.rows[0], row("Amiya", "198.0k", true, false));
    }

    #[test]
    fn it_shows_over_a_wide_picture_only() {
        let mut upright = update(Screen::Away);
        (upright.width, upright.height) = (864, 1920);
        assert!(!panel(&upright, Look::default(), "", 12, None).visible);
        assert!(!panel(&update(Screen::Hidden), Look::default(), "", 12, None).visible);
        assert!(!panel(&update(Screen::Battle), Look { show: false, ..Look::default() }, "", 12, None).visible);
    }

    #[test]
    fn it_can_show_only_the_skills_that_are_on() {
        let only = Look { only_skills: true, scale: 1.25, ..Look::default() };
        let p = panel(&update(Screen::Battle), only, "Second form", 12, None);
        assert_eq!(p.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Amiya"]);
        assert_eq!((p.form.as_str(), p.scale, p.note.as_str()), ("Second form", 1.25, ""));
        let mut quiet = update(Screen::Battle);
        quiet.battle.operators[0].skill_active = false;
        let p = panel(&quiet, only, "", 12, None);
        assert_eq!((p.rows.len(), p.note.as_str()), (0, "No skill is on"));
    }

    /// Twelve operators: the first has left the field with the most damage,
    /// the last has its skill on.
    fn full(screen: Screen) -> Update {
        let mut full = update(screen);
        let one = full.battle.operators[0].clone();
        full.battle.operators = (0..12)
            .map(|i| dps_core::OperatorSnapshot {
                id: i.to_string(),
                name: format!("op {i}"),
                skill_active: i == 11,
                deployed: i != 0,
                total_damage: if i == 0 { 9999.0 } else { i as f64 },
                ..one.clone()
            })
            .collect();
        full
    }

    #[test]
    fn a_big_squad_stays_a_small_panel() {
        let names = |room| {
            let p = panel(&full(Screen::Battle), Look::default(), "", room, None);
            assert!(p.rows.len() + usize::from(!p.note.is_empty()) <= room.min(MOST_LINES));
            (p.rows.into_iter().map(|r| r.name).collect::<Vec<_>>(), p.note)
        };
        // However much room there is, it hides little of the field.
        let all = names(12);
        assert_eq!((all.0.len(), all.1.as_str()), (MOST_LINES - 1, "+7 more in the app"));
        // The skill that's on stays, then whoever is on the field with the
        // most damage; the one who left goes first. Squad order is kept.
        assert_eq!(names(4), (["op 9", "op 10", "op 11"].map(String::from).to_vec(), "+9 more in the app".into()));
        // One line is the skill that's on; none is the top bar alone.
        assert_eq!(names(1), (vec!["op 11".to_string()], String::new()));
        assert_eq!(names(0), (Vec::new(), String::new()));

        // Between battles the note takes a line of its own.
        let p = panel(&full(Screen::Away), Look::default(), "", 12, None);
        assert_eq!((p.rows.len(), p.note.as_str()), (MOST_LINES - 2, "No battle on screen · +8"));
        let mut few = full(Screen::Away);
        few.battle.operators.truncate(5);
        let p = panel(&few, Look::default(), "", 12, None);
        assert_eq!((p.rows.len(), p.note.as_str()), (5, "No battle on screen"));
        let p = panel(&few, Look::default(), "", 1, None);
        assert_eq!((p.rows.len(), p.note.as_str()), (0, "No battle on screen · +5"));
    }

    #[test]
    fn it_goes_while_an_operator_just_placed_is_looked_for() {
        let mut looking = update(Screen::Battle);
        looking.looking = true;
        assert!(!panel(&looking, Look::default(), "", 12, Some(&shape())).visible);
        // Nothing is found in a pause, or once the battle is over: it's back.
        for screen in [Screen::Paused, Screen::Away, Screen::Looking] {
            looking.screen = screen;
            assert!(panel(&looking, Look::default(), "", 12, Some(&shape())).visible, "{screen:?}");
        }
    }

    #[test]
    fn it_has_only_as_many_lines_as_keep_it_off_the_operators() {
        let lines = |all: Vec<Bars>| {
            let mut u = full(Screen::Battle);
            u.bars = all;
            let p = panel(&u, Look::default(), "", 12, Some(&shape()));
            (p.rows.len() + usize::from(!p.note.is_empty()), p.warn)
        };
        // Its lines start 74 + 8 under its top at 205, 40 apart: three end
        // at 415, four at 455. Bars at 450 leave room for three.
        assert_eq!(lines(Vec::new()), (MOST_LINES, false));
        assert_eq!(lines(vec![bars("1", 200.0, 450.0)]), (3, false));
        assert_eq!(lines(vec![bars("1", 200.0, 450.0), bars("2", 300.0, 330.0)]), (0, false));
        // Beside it, above it or under it, bars are in nobody's way.
        assert_eq!(lines(vec![bars("1", 480.0, 300.0), bars("2", 100.0, 160.0), bars("3", 100.0, 560.0)]), (MOST_LINES, false));
        // Bars that end just left of a panel on the other side.
        let mut right = shape();
        right.left = 2400.0 - 21.0 - 430.0;
        let mut u = full(Screen::Battle);
        u.bars = vec![bars("1", 1780.0, 300.0)];
        assert_eq!(panel(&u, Look::default(), "", 12, Some(&right)).rows.len(), MOST_LINES - 1);
        u.bars = vec![bars("1", 1800.0, 300.0)];
        assert_eq!(panel(&u, Look::default(), "", 12, Some(&right)).rows.len(), 0);

        // In a pause it keeps off them still; after the battle they're gone.
        let mut u = full(Screen::Paused);
        u.bars = vec![bars("1", 200.0, 230.0)];
        let p = panel(&u, Look::default(), "", 12, Some(&shape()));
        assert_eq!((p.rows.len(), p.warn, p.state.as_str()), (0, true, "Hides op 1"));
        u.screen = Screen::Away;
        let p = panel(&u, Look::default(), "", 12, Some(&shape()));
        let free = panel(&u, Look::default(), "", 12, None).rows.len();
        assert_eq!((p.rows.len(), p.warn, p.state.as_str()), (free, false, "Live DPS"));
        assert!(free > 0);
    }

    #[test]
    fn it_says_so_when_it_hides_an_operator_all_the_same() {
        let mut u = update(Screen::Battle);
        u.bars = vec![bars("a", 200.0, 230.0)];
        u.unseen = vec!["a".into(), "b".into()];
        u.battle.operators[0].skill_active = false;
        let p = panel(&u, Look::default(), "", 12, Some(&shape()));
        assert!(p.visible && p.warn && p.rows.is_empty() && p.note.is_empty());
        assert_eq!((p.state.as_str(), p.team.as_str()), ("Hides Amiya", ""));
        u.bars.push(bars("b", 250.0, 215.0));
        assert_eq!(panel(&u, Look::default(), "", 12, Some(&shape())).state, "Hides 2 operators");

        // Out from under it, whoever can't be seen is marked as long as
        // that lasts: there may be more damage than is counted.
        u.bars.clear();
        let p = panel(&u, Look::default(), "", 12, Some(&shape()));
        assert!(!p.warn);
        assert_eq!(p.rows, [row("Amiya", "198.0k?", false, false), row("Blaze", "?", false, true)]);
    }

    #[test]
    fn a_panel_left_low_moves_up_as_it_grows() {
        let mut low = shape();
        low.down = 800.0;
        // Alone, the top bar sits as low as it may: 864 - 74.
        assert_eq!((low.top(0), low.top(4)), (790.0, 864.0 - 250.0));
        // Bars it would only reach by growing upwards cost it lines too.
        let all = [bars("1", 200.0, 700.0)];
        assert_eq!(low.clear_of(&all, 6), (1, Vec::new()));
        // Never above the corner buttons, though; and folded it has no lines to give up.
        low.down = 100.0;
        assert_eq!(low.top(6), 184.0);
        let folded = Shape { gaps: 0.0, line: 0.0, ..shape() };
        assert_eq!(folded.clear_of(&[bars("1", 200.0, 450.0)], 6), (6, Vec::new()));
        assert_eq!(folded.clear_of(&all[..0], 6).0, 6);
    }

    #[test]
    fn where_it_is_comes_from_the_phone() {
        let s = shape();
        assert_eq!(s.cover(), Some([21.0 / 2400.0, 205.0 / 1080.0, 451.0 / 2400.0, 455.0 / 1080.0]));
        // Not drawn, it hides nothing; before it's known where it is, there's no telling.
        assert_eq!(Shape::from_numbers(&[2400, 1080, 21, 430, 0, 0, 205, 184, 864, 74, 16, 40, 0]).unwrap().cover(), None);
        assert_eq!(Shape::from_numbers(&[2400, 1080, -1, 430, 0, 0, 205, 184, 864, 74, 16, 40, 0]), None);
        assert_eq!(Shape::from_numbers(&[2400, 1080, 21, 430]), None);
        assert_eq!(Shape::from_numbers(&[0; Shape::NUMBERS]), None);
    }

    #[test]
    fn numbers_fit_their_column() {
        assert_eq!(["0", "999", "1,000", "1,234,567"].map(String::from), [0.2, 999.0, 1000.0, 1_234_567.0].map(grouped));
        assert_eq!(["9,999", "10.0k", "999.9k", "1.00M"].map(String::from), [9_999.0, 10_000.0, 999_949.0, 999_950.0].map(short));
    }
}
