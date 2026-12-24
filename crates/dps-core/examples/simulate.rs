//! Replays a scripted battle the way the overlay will see one: frames at
//! 10 fps, with events arriving from the recognizer between frames.
//!
//! Run with: cargo run -p dps-core --example simulate

use dps_core::{AttackProfile, Battle, BattleEvent, BattleSnapshot, DamageType, Enemy, OperatorSetup};

const FPS: u32 = 10;

fn squad() -> Vec<OperatorSetup> {
    let sniper = AttackProfile { base_atk: 620.0, base_interval: 1.0, ..Default::default() };
    let caster = AttackProfile {
        damage_type: DamageType::Arts,
        base_atk: 680.0,
        base_interval: 1.6,
        ..Default::default()
    };
    let defender = AttackProfile { base_atk: 450.0, base_interval: 1.2, ..Default::default() };
    vec![
        OperatorSetup {
            id: "sniper".into(),
            name: "Example Sniper".into(),
            skill: AttackProfile { atk_pct: 0.5, aspd: 130.0, ..sniper.clone() },
            normal: sniper,
            ..Default::default()
        },
        OperatorSetup {
            id: "caster".into(),
            name: "Example Caster".into(),
            skill: AttackProfile { atk_scale: 1.7, targets: 2.0, ..caster.clone() },
            normal: caster,
            ..Default::default()
        },
        OperatorSetup {
            id: "defender".into(),
            name: "Example Defender".into(),
            skill: defender.clone(),
            normal: defender,
            ..Default::default()
        },
    ]
}

/// (real seconds, event)
fn script() -> Vec<(f64, BattleEvent)> {
    use BattleEvent::*;
    let op = |s: &str| s.to_string();
    vec![
        (0.0, Deployed { op: op("sniper") }),
        (2.0, SpeedChanged { speed: 2.0 }),
        (3.0, Deployed { op: op("caster") }),
        (6.0, SkillStarted { op: op("sniper") }),
        (10.0, SkillEnded { op: op("sniper") }),
        (11.0, Paused),
        (14.0, Resumed),
        (15.0, SkillStarted { op: op("caster") }),
        (18.0, Retreated { op: op("caster") }),
        (20.0, Paused),
    ]
}

fn describe(e: &BattleEvent) -> String {
    match e {
        BattleEvent::Deployed { op } => format!("{op} deployed"),
        BattleEvent::Retreated { op } => format!("{op} retreated"),
        BattleEvent::SkillStarted { op } => format!("{op} skill on"),
        BattleEvent::SkillEnded { op } => format!("{op} skill off"),
        BattleEvent::SkillLost { op } => format!("{op} skill out of sight"),
        BattleEvent::SkillFound { op } => format!("{op} skill in sight again"),
        BattleEvent::SpeedChanged { speed } => format!("speed {speed}x"),
        BattleEvent::Paused => "paused".into(),
        BattleEvent::Resumed => "resumed".into(),
        BattleEvent::EnemyChanged { .. } => "enemy changed".into(),
    }
}

fn row(real: f64, what: &str, s: &BattleSnapshot) {
    let ops: Vec<String> = s
        .operators
        .iter()
        .map(|o| format!("{:>6.0} /{:>7.0}", o.live_dps, o.total_damage))
        .collect();
    println!("{real:>5.1}s {:>6.1}s  {what:<18} {:>6.0}   {}", s.game_time, s.team_live_dps, ops.join("   "));
}

fn main() {
    let enemy = Enemy { def: 350.0, res: 20.0 };
    let mut battle = Battle::new(enemy, squad());

    let header: Vec<String> = battle.snapshot().operators.iter().map(|o| format!("{:>15}", o.id)).collect();
    println!("Enemy DEF {} / RES {}   (per operator: live DPS / total damage)\n", enemy.def, enemy.res);
    println!("  real    game  event              team     {}", header.join("   "));

    let mut events = script().into_iter().peekable();
    let last_frame = (20.0 * f64::from(FPS)) as u32;
    for frame in 0..=last_frame {
        let now = f64::from(frame) / f64::from(FPS);
        if frame > 0 {
            battle.tick(1.0 / f64::from(FPS));
        }
        while let Some((at, _)) = events.peek() {
            if *at > now + 1e-9 {
                break;
            }
            let (_, event) = events.next().unwrap();
            let label = describe(&event);
            if let Err(err) = battle.apply(event) {
                eprintln!("recognizer error: {err}");
            }
            row(now, &label, &battle.snapshot());
        }
    }

    let s = battle.snapshot();
    println!("\nSummary after {:.1}s of game time:", s.game_time);
    for o in &s.operators {
        println!(
            "  {:<17} total {:>8.0}   avg DPS {:>6.0}   on field {:>5.1}s   skill {:>4.1}s",
            o.name, o.total_damage, o.average_dps, o.time_deployed, o.time_skill
        );
    }
    println!("\nWhat the overlay receives each frame (JSON):");
    println!("{}", serde_json::to_string_pretty(&s.operators[0]).unwrap());
}
