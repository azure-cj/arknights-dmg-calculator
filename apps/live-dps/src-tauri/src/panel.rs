//! What the panel over the game shows on Android, ready to be drawn. (On PC
//! the panel is a page of its own: `ui/overlay.js`.)

use dps_capture::{Screen, Update};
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
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Row {
    pub name: String,
    pub dps: String,
    pub sum: String,
    pub skill: bool,
    pub off: bool,
}

pub fn panel(update: &Update, wanted: bool, right: bool) -> Panel {
    let battle = &update.battle;
    let running = update.screen == Screen::Battle;
    let in_battle = running || update.screen == Screen::Paused;
    let rows: Vec<Row> = battle
        .operators
        .iter()
        .filter(|o| o.deployed || o.time_deployed > 0.0)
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
    let note = match update.screen {
        Screen::Looking => "Waiting for the stage to start",
        Screen::Away => "No battle on screen",
        _ if rows.is_empty() => "Place an operator",
        _ => "",
    };
    Panel {
        visible: wanted && update.screen != Screen::Hidden && update.width > update.height,
        right,
        state,
        team: if in_battle {
            format!("{} /s", grouped(battle.team_live_dps))
        } else if rows.is_empty() {
            String::new()
        } else {
            short(battle.team_total_damage)
        },
        rows,
        note: note.into(),
    }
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
        let p = panel(&update(Screen::Battle), true, false);
        assert!(p.visible && !p.right);
        assert_eq!((p.state.as_str(), p.team.as_str(), p.note.as_str()), ("2×  1:06", "3,000 /s", ""));
        let row = |name: &str, dps: &str, sum: &str, skill, off| Row { name: name.into(), dps: dps.into(), sum: sum.into(), skill, off };
        assert_eq!(p.rows, [row("Amiya", "3,000", "198.0k", true, false), row("Blaze", "–", "0", false, true)]);
    }

    #[test]
    fn after_the_battle_the_total_stays() {
        let p = panel(&update(Screen::Away), true, true);
        assert!(p.visible && p.right);
        assert_eq!((p.state.as_str(), p.team.as_str(), p.note.as_str()), ("Live DPS", "198.0k", "No battle on screen"));
    }

    #[test]
    fn it_shows_over_a_wide_picture_only() {
        let mut upright = update(Screen::Away);
        (upright.width, upright.height) = (864, 1920);
        assert!(!panel(&upright, true, false).visible);
        assert!(!panel(&update(Screen::Hidden), true, false).visible);
        assert!(!panel(&update(Screen::Battle), false, false).visible);
    }

    #[test]
    fn numbers_fit_their_column() {
        assert_eq!(["0", "999", "1,000", "1,234,567"].map(String::from), [0.2, 999.0, 1000.0, 1_234_567.0].map(grouped));
        assert_eq!(["9,999", "10.0k", "999.9k", "1.00M"].map(String::from), [9_999.0, 10_000.0, 999_949.0, 999_950.0].map(short));
    }
}
