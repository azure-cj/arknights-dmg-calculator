//! What the panel over the game shows on Android, ready to be drawn. (On PC
//! the panel is a page of its own: `ui/overlay.js`.)

use dps_capture::{Screen, Update};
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
    pub dps: String,
    pub sum: String,
    pub skill: bool,
    pub off: bool,
}

/// `form` is the name of the boss's form, empty without one. `room` is how
/// many lines fit between the game's corner buttons and its deploy bar.
pub fn panel(update: &Update, look: Look, form: &str, room: usize) -> Panel {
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
    // What's said between battles takes a line as well.
    let (kept, left_out) = fitting(&wanted, room.saturating_sub(usize::from(no_battle.is_some())));
    let rows: Vec<Row> = kept
        .into_iter()
        .map(|o| Row {
            name: o.name.clone(),
            // Only a skill that's on counts.
            dps: if o.skill_active { grouped(o.live_dps) } else { "–".into() },
            sum: short(o.total_damage),
            skill: o.skill_active,
            off: !o.deployed,
        })
        .collect();
    let state = match update.screen {
        Screen::Battle => format!("{}×  {}", battle.speed, clock(battle.game_time)),
        Screen::Paused => format!("Paused  {}", clock(battle.game_time)),
        _ => "Live DPS".into(),
    };
    let note = match no_battle {
        Some(why) if left_out > 0 => format!("{why} · +{left_out}"),
        Some(why) => why.into(),
        _ if seen.is_empty() => "Place an operator".into(),
        _ if rows.is_empty() => "No skill is on".into(),
        _ if left_out > 0 => format!("+{left_out} more in the app"),
        _ => String::new(),
    };
    Panel {
        visible: look.show && update.screen != Screen::Hidden && update.width > update.height,
        right: look.right,
        state,
        team: if in_battle {
            format!("{} /s", grouped(battle.team_live_dps))
        } else if seen.is_empty() {
            String::new()
        } else {
            short(battle.team_total_damage)
        },
        rows,
        note,
        form: form.into(),
        scale: look.scale,
    }
}

/// The operators that fit in `room` lines, in squad order, and how many
/// don't. When they don't all fit, whoever has a skill on comes first, then
/// whoever is on the field, then whoever did the most; and one line goes to
/// saying how many are left out.
fn fitting<'a>(operators: &[&'a OperatorSnapshot], room: usize) -> (Vec<&'a OperatorSnapshot>, usize) {
    if operators.len() <= room {
        return (operators.to_vec(), 0);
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
        }
    }

    #[test]
    fn a_battle_shows_its_clock_and_whoever_was_placed() {
        let p = panel(&update(Screen::Battle), Look::default(), "", 12);
        assert!(p.visible && !p.right);
        assert_eq!((p.state.as_str(), p.team.as_str(), p.note.as_str()), ("2×  1:06", "3,000 /s", ""));
        let row = |name: &str, dps: &str, sum: &str, skill, off| Row { name: name.into(), dps: dps.into(), sum: sum.into(), skill, off };
        assert_eq!(p.rows, [row("Amiya", "3,000", "198.0k", true, false), row("Blaze", "–", "0", false, true)]);
    }

    #[test]
    fn after_the_battle_the_total_stays() {
        let p = panel(&update(Screen::Away), Look { right: true, ..Look::default() }, "", 12);
        assert!(p.visible && p.right);
        assert_eq!((p.state.as_str(), p.team.as_str(), p.note.as_str()), ("Live DPS", "198.0k", "No battle on screen"));
    }

    #[test]
    fn it_shows_over_a_wide_picture_only() {
        let mut upright = update(Screen::Away);
        (upright.width, upright.height) = (864, 1920);
        assert!(!panel(&upright, Look::default(), "", 12).visible);
        assert!(!panel(&update(Screen::Hidden), Look::default(), "", 12).visible);
        assert!(!panel(&update(Screen::Battle), Look { show: false, ..Look::default() }, "", 12).visible);
    }

    #[test]
    fn it_can_show_only_the_skills_that_are_on() {
        let only = Look { only_skills: true, scale: 1.25, ..Look::default() };
        let p = panel(&update(Screen::Battle), only, "Second form", 12);
        assert_eq!(p.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Amiya"]);
        assert_eq!((p.form.as_str(), p.scale, p.note.as_str()), ("Second form", 1.25, ""));
        let mut quiet = update(Screen::Battle);
        quiet.battle.operators[0].skill_active = false;
        let p = panel(&quiet, only, "", 12);
        assert_eq!((p.rows.len(), p.note.as_str()), (0, "No skill is on"));
    }

    #[test]
    fn a_big_squad_keeps_clear_of_the_deploy_bar() {
        let mut full = update(Screen::Battle);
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
        let names = |room| {
            let p = panel(&full, Look::default(), "", room);
            assert!(p.rows.len() + usize::from(!p.note.is_empty()) <= room.max(2));
            (p.rows.into_iter().map(|r| r.name).collect::<Vec<_>>(), p.note)
        };
        assert_eq!(names(12).0.len(), 12);
        // The skill that's on stays, then whoever is on the field with the
        // most damage; the one who left goes first. Squad order is kept.
        assert_eq!(names(4), (["op 9", "op 10", "op 11"].map(String::from).to_vec(), "+9 more in the app".into()));
        assert_eq!(names(0).0, ["op 11"]);

        // Between battles the note takes a line of its own.
        full.screen = Screen::Away;
        let p = panel(&full, Look::default(), "", 12);
        assert_eq!((p.rows.len(), p.note.as_str()), (10, "No battle on screen · +2"));
        let p = panel(&full, Look::default(), "", 13);
        assert_eq!((p.rows.len(), p.note.as_str()), (12, "No battle on screen"));
    }

    #[test]
    fn numbers_fit_their_column() {
        assert_eq!(["0", "999", "1,000", "1,234,567"].map(String::from), [0.2, 999.0, 1000.0, 1_234_567.0].map(grouped));
        assert_eq!(["9,999", "10.0k", "999.9k", "1.00M"].map(String::from), [9_999.0, 10_000.0, 999_949.0, 999_950.0].map(short));
    }
}
