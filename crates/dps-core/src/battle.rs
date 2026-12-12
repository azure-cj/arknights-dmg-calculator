//! Live battle tracker.
//!
//! The screen recognizer (on Android or PC) turns frames into [`BattleEvent`]s
//! and calls [`Battle::tick`] with the real time since the last frame. The
//! tracker keeps a game clock that respects 2x speed and pause, switches each
//! operator between its normal and skill profile, and accumulates estimated
//! damage. The overlay renders [`Battle::snapshot`].

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::damage::{AttackProfile, Enemy};

/// One squad member, with damage profiles already built from game data.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OperatorSetup {
    pub id: String,
    pub name: String,
    pub normal: AttackProfile,
    /// Used while a timed or ammo skill is active.
    pub skill: AttackProfile,
    /// An automatic "next attack" skill (Power Strike, Double Tap). It never
    /// shows as active, so it is averaged into normal attacks instead.
    #[serde(default)]
    pub proc_skill: Option<ProcSkill>,
    /// A manual instant skill. Activating it deals this attack once instead
    /// of switching to the skill profile.
    #[serde(default)]
    pub burst: Option<AttackProfile>,
}

/// One attack in every `every_attacks` uses `profile` instead of the normal attack.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProcSkill {
    pub profile: AttackProfile,
    pub every_attacks: f64,
}

impl OperatorSetup {
    /// DPS outside a timed skill, including any averaged-in proc skill.
    pub fn normal_dps(&self, enemy: &Enemy) -> f64 {
        let normal = self.normal.dps(enemy);
        match &self.proc_skill {
            Some(p) if p.every_attacks >= 1.0 => {
                let n = p.every_attacks;
                normal * (n - 1.0) / n + p.profile.dps(enemy) / n
            }
            _ => normal,
        }
    }

    /// DPS while a timed or ammo skill is active.
    pub fn skill_dps(&self, enemy: &Enemy) -> f64 {
        self.skill.dps(enemy)
    }

    /// Damage of one use of an instant skill, if this operator has one.
    pub fn burst_damage(&self, enemy: &Enemy) -> Option<f64> {
        self.burst.as_ref().map(|b| b.hit_damage(enemy) * b.hits_per_attack * b.targets)
    }
}

/// Something the recognizer saw happen on screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BattleEvent {
    Deployed { op: String },
    /// Retreated by the player or knocked out.
    Retreated { op: String },
    SkillStarted { op: String },
    SkillEnded { op: String },
    /// Game speed, normally 1.0 or 2.0.
    SpeedChanged { speed: f64 },
    Paused,
    Resumed,
    /// The enemy the numbers are computed against.
    EnemyChanged { enemy: Enemy },
}

#[derive(Clone, Debug, PartialEq)]
pub enum BattleError {
    UnknownOperator(String),
    /// A skill event arrived for an operator that isn't on the field; usually
    /// the recognizer attributed a skill bar to the wrong operator.
    NotDeployed(String),
    InvalidSpeed(f64),
}

impl fmt::Display for BattleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownOperator(op) => write!(f, "operator `{op}` is not in the squad"),
            Self::NotDeployed(op) => write!(f, "operator `{op}` is not deployed"),
            Self::InvalidSpeed(s) => write!(f, "game speed must be positive, got {s}"),
        }
    }
}

impl std::error::Error for BattleError {}

#[derive(Clone, Debug)]
struct OperatorState {
    setup: OperatorSetup,
    deployed: bool,
    skill_active: bool,
    total_damage: f64,
    time_deployed: f64,
    time_skill: f64,
    bursts: u32,
}

impl OperatorState {
    fn live_dps(&self, enemy: &Enemy) -> f64 {
        match (self.deployed, self.skill_active) {
            (false, _) => 0.0,
            (true, true) => self.setup.skill_dps(enemy),
            (true, false) => self.setup.normal_dps(enemy),
        }
    }
}

/// What the overlay shows for one operator. DPS is per second of game time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OperatorSnapshot {
    pub id: String,
    pub name: String,
    pub deployed: bool,
    pub skill_active: bool,
    pub live_dps: f64,
    pub total_damage: f64,
    /// Total damage divided by time on the field.
    pub average_dps: f64,
    pub time_deployed: f64,
    pub time_skill: f64,
    /// Times an instant (burst) skill was used.
    pub bursts: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BattleSnapshot {
    pub game_time: f64,
    pub speed: f64,
    pub paused: bool,
    pub enemy: Enemy,
    pub team_live_dps: f64,
    pub team_total_damage: f64,
    pub operators: Vec<OperatorSnapshot>,
}

#[derive(Clone, Debug)]
pub struct Battle {
    enemy: Enemy,
    game_time: f64,
    speed: f64,
    paused: bool,
    ops: Vec<OperatorState>,
}

impl Battle {
    pub fn new(enemy: Enemy, squad: Vec<OperatorSetup>) -> Self {
        let ops = squad
            .into_iter()
            .map(|setup| OperatorState {
                setup,
                deployed: false,
                skill_active: false,
                total_damage: 0.0,
                time_deployed: 0.0,
                time_skill: 0.0,
                bursts: 0,
            })
            .collect();
        Self { enemy, game_time: 0.0, speed: 1.0, paused: false, ops }
    }

    pub fn game_time(&self) -> f64 {
        self.game_time
    }

    /// Advance by `real_dt` seconds of wall-clock time.
    pub fn tick(&mut self, real_dt: f64) {
        if self.paused || real_dt.is_nan() || real_dt <= 0.0 {
            return;
        }
        let dt = real_dt * self.speed;
        self.game_time += dt;
        let enemy = self.enemy;
        for op in self.ops.iter_mut().filter(|op| op.deployed) {
            op.total_damage += op.live_dps(&enemy) * dt;
            op.time_deployed += dt;
            if op.skill_active {
                op.time_skill += dt;
            }
        }
    }

    /// Apply an event at the current time. Call [`Battle::tick`] first so
    /// time up to the event is counted with the old state.
    ///
    /// Repeated detections are harmless: deploying a deployed operator or
    /// ending a skill that isn't active does nothing.
    pub fn apply(&mut self, event: BattleEvent) -> Result<(), BattleError> {
        match event {
            BattleEvent::Deployed { op } => self.op_mut(&op)?.deployed = true,
            BattleEvent::Retreated { op } => {
                let s = self.op_mut(&op)?;
                s.deployed = false;
                s.skill_active = false;
            }
            BattleEvent::SkillStarted { op } => {
                let enemy = self.enemy;
                let s = self.op_mut(&op)?;
                if !s.deployed {
                    return Err(BattleError::NotDeployed(op));
                }
                if let Some(damage) = s.setup.burst_damage(&enemy) {
                    s.total_damage += damage;
                    s.bursts += 1;
                } else {
                    s.skill_active = true;
                }
            }
            BattleEvent::SkillEnded { op } => self.op_mut(&op)?.skill_active = false,
            BattleEvent::SpeedChanged { speed } => {
                if !(speed.is_finite() && speed > 0.0) {
                    return Err(BattleError::InvalidSpeed(speed));
                }
                self.speed = speed;
            }
            BattleEvent::Paused => self.paused = true,
            BattleEvent::Resumed => self.paused = false,
            BattleEvent::EnemyChanged { enemy } => self.enemy = enemy,
        }
        Ok(())
    }

    /// Starts the numbers over without forgetting what's going on: the clock
    /// and every operator's damage and times go back to zero, while who is
    /// on the field, whose skill is on, the speed and the enemy stay.
    pub fn clear_numbers(&mut self) {
        self.game_time = 0.0;
        for op in &mut self.ops {
            op.total_damage = 0.0;
            op.time_deployed = 0.0;
            op.time_skill = 0.0;
            op.bursts = 0;
        }
    }

    pub fn snapshot(&self) -> BattleSnapshot {
        let operators: Vec<OperatorSnapshot> = self
            .ops
            .iter()
            .map(|op| OperatorSnapshot {
                id: op.setup.id.clone(),
                name: op.setup.name.clone(),
                deployed: op.deployed,
                skill_active: op.skill_active,
                live_dps: op.live_dps(&self.enemy),
                total_damage: op.total_damage,
                average_dps: if op.time_deployed > 0.0 { op.total_damage / op.time_deployed } else { 0.0 },
                time_deployed: op.time_deployed,
                time_skill: op.time_skill,
                bursts: op.bursts,
            })
            .collect();
        BattleSnapshot {
            game_time: self.game_time,
            speed: self.speed,
            paused: self.paused,
            enemy: self.enemy,
            team_live_dps: operators.iter().map(|o| o.live_dps).sum(),
            team_total_damage: operators.iter().map(|o| o.total_damage).sum(),
            operators,
        }
    }

    fn op_mut(&mut self, id: &str) -> Result<&mut OperatorState, BattleError> {
        self.ops
            .iter_mut()
            .find(|op| op.setup.id == id)
            .ok_or_else(|| BattleError::UnknownOperator(id.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::DamageType;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    const ENEMY: Enemy = Enemy { def: 200.0, res: 0.0 };

    /// Normal: 500 per hit, 1 hit/s = 500 DPS vs ENEMY.
    /// Skill: 700 * 2.0 - 200 = 1200 per hit, 1 hit/s = 1200 DPS vs ENEMY.
    fn guard() -> OperatorSetup {
        let normal = AttackProfile { base_atk: 700.0, base_interval: 1.0, ..Default::default() };
        let skill = AttackProfile { atk_scale: 2.0, ..normal.clone() };
        OperatorSetup { id: "guard".into(), name: "Guard".into(), normal, skill, ..Default::default() }
    }

    /// 400 arts per hit every 2s = 200 DPS vs ENEMY (0 RES).
    fn caster() -> OperatorSetup {
        let normal = AttackProfile {
            damage_type: DamageType::Arts,
            base_atk: 400.0,
            base_interval: 2.0,
            ..Default::default()
        };
        OperatorSetup {
            id: "caster".into(),
            name: "Caster".into(),
            skill: normal.clone(),
            normal,
            ..Default::default()
        }
    }

    fn deployed(op: &str) -> BattleEvent {
        BattleEvent::Deployed { op: op.into() }
    }

    fn battle() -> Battle {
        Battle::new(ENEMY, vec![guard(), caster()])
    }

    fn op<'a>(s: &'a BattleSnapshot, id: &str) -> &'a OperatorSnapshot {
        s.operators.iter().find(|o| o.id == id).unwrap()
    }

    #[test]
    fn only_deployed_operators_deal_damage() {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.tick(10.0);
        let s = b.snapshot();
        assert!(close(op(&s, "guard").total_damage, 5000.0));
        assert!(close(op(&s, "guard").live_dps, 500.0));
        assert!(close(op(&s, "caster").total_damage, 0.0));
        assert!(close(op(&s, "caster").live_dps, 0.0));
    }

    #[test]
    fn clearing_the_numbers_keeps_what_is_going_on() {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.apply(BattleEvent::SkillStarted { op: "guard".into() }).unwrap();
        b.apply(BattleEvent::SpeedChanged { speed: 2.0 }).unwrap();
        b.tick(5.0);
        assert!(op(&b.snapshot(), "guard").total_damage > 0.0);

        b.clear_numbers();
        let s = b.snapshot();
        let guard = op(&s, "guard");
        assert_eq!((s.game_time, s.team_total_damage), (0.0, 0.0));
        assert_eq!((guard.total_damage, guard.time_deployed, guard.time_skill, guard.bursts), (0.0, 0.0, 0.0, 0));
        // Still on the field with the skill on, at double speed.
        assert!(guard.deployed && guard.skill_active);
        assert!(close(guard.live_dps, 1200.0));
        assert_eq!(s.speed, 2.0);
        b.tick(1.0);
        let s = b.snapshot();
        assert!(close(s.game_time, 2.0));
        assert!(close(op(&s, "guard").total_damage, 2400.0));
    }

    #[test]
    fn double_speed_doubles_game_time() {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.apply(BattleEvent::SpeedChanged { speed: 2.0 }).unwrap();
        b.tick(5.0);
        let s = b.snapshot();
        assert!(close(s.game_time, 10.0));
        assert!(close(op(&s, "guard").total_damage, 5000.0));
        // DPS is per game second, so it doesn't change with speed.
        assert!(close(op(&s, "guard").live_dps, 500.0));
    }

    #[test]
    fn pause_stops_the_clock() {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.tick(2.0);
        b.apply(BattleEvent::Paused).unwrap();
        b.tick(30.0);
        b.apply(BattleEvent::Resumed).unwrap();
        b.tick(1.0);
        let s = b.snapshot();
        assert!(close(s.game_time, 3.0));
        assert!(close(op(&s, "guard").total_damage, 1500.0));
    }

    #[test]
    fn skill_switches_profile_and_average_reflects_both() {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.tick(10.0); // 10s * 500
        b.apply(BattleEvent::SkillStarted { op: "guard".into() }).unwrap();
        assert!(close(op(&b.snapshot(), "guard").live_dps, 1200.0));
        b.tick(10.0); // 10s * 1200
        b.apply(BattleEvent::SkillEnded { op: "guard".into() }).unwrap();
        let s = b.snapshot();
        let g = op(&s, "guard");
        assert!(close(g.total_damage, 17000.0));
        assert!(close(g.average_dps, 850.0));
        assert!(close(g.time_skill, 10.0));
        assert!(close(g.live_dps, 500.0));
    }

    #[test]
    fn retreat_ends_skill_and_stops_damage_but_keeps_total() {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.apply(BattleEvent::SkillStarted { op: "guard".into() }).unwrap();
        b.tick(1.0);
        b.apply(BattleEvent::Retreated { op: "guard".into() }).unwrap();
        b.tick(10.0);
        let s = b.snapshot();
        let g = op(&s, "guard");
        assert!(!g.deployed && !g.skill_active);
        assert!(close(g.total_damage, 1200.0));

        // Redeploying continues from the previous total with the normal profile.
        b.apply(deployed("guard")).unwrap();
        b.tick(1.0);
        assert!(close(op(&b.snapshot(), "guard").total_damage, 1700.0));
    }

    #[test]
    fn proc_skill_is_averaged_into_normal_attacks() {
        // Every 5th attack hits for 1200 instead of 500: (4 * 500 + 1200) / 5 = 640.
        let mut g = guard();
        g.proc_skill = Some(ProcSkill { profile: g.skill.clone(), every_attacks: 5.0 });
        let mut b = Battle::new(ENEMY, vec![g]);
        b.apply(deployed("guard")).unwrap();
        assert!(close(op(&b.snapshot(), "guard").live_dps, 640.0));
        b.tick(10.0);
        assert!(close(op(&b.snapshot(), "guard").total_damage, 6400.0));
    }

    #[test]
    fn burst_skill_deals_damage_once_without_activating() {
        let mut g = guard();
        g.burst = Some(AttackProfile { hits_per_attack: 3.0, ..g.skill.clone() });
        let mut b = Battle::new(ENEMY, vec![g]);
        b.apply(deployed("guard")).unwrap();
        b.apply(BattleEvent::SkillStarted { op: "guard".into() }).unwrap();
        let s = b.snapshot();
        let g = op(&s, "guard");
        assert!(!g.skill_active);
        assert_eq!(g.bursts, 1);
        assert!(close(g.total_damage, 3600.0)); // 3 hits of 1200
        assert!(close(g.live_dps, 500.0));
    }

    #[test]
    fn team_totals_sum_operators() {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.apply(deployed("caster")).unwrap();
        b.tick(4.0);
        let s = b.snapshot();
        assert!(close(s.team_live_dps, 700.0));
        assert!(close(s.team_total_damage, 2800.0));
    }

    #[test]
    fn changing_enemy_changes_live_dps() {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.apply(BattleEvent::EnemyChanged { enemy: Enemy { def: 600.0, res: 0.0 } }).unwrap();
        assert!(close(op(&b.snapshot(), "guard").live_dps, 100.0));
    }

    #[test]
    fn repeated_detections_are_harmless() {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.apply(deployed("guard")).unwrap();
        b.apply(BattleEvent::SkillEnded { op: "guard".into() }).unwrap();
        b.apply(BattleEvent::Retreated { op: "caster".into() }).unwrap();
        b.tick(1.0);
        assert!(close(b.snapshot().team_total_damage, 500.0));
    }

    #[test]
    fn bad_events_are_rejected() {
        let mut b = battle();
        assert_eq!(
            b.apply(deployed("nobody")),
            Err(BattleError::UnknownOperator("nobody".into()))
        );
        assert_eq!(
            b.apply(BattleEvent::SkillStarted { op: "guard".into() }),
            Err(BattleError::NotDeployed("guard".into()))
        );
        assert_eq!(
            b.apply(BattleEvent::SpeedChanged { speed: 0.0 }),
            Err(BattleError::InvalidSpeed(0.0))
        );
    }

    #[test]
    fn events_use_tagged_json() {
        let json = r#"[
            {"type":"deployed","op":"guard"},
            {"type":"speed_changed","speed":2.0},
            {"type":"paused"},
            {"type":"enemy_changed","enemy":{"def":100.0,"res":10.0}}
        ]"#;
        let events: Vec<BattleEvent> = serde_json::from_str(json).unwrap();
        assert_eq!(events[0], deployed("guard"));
        assert_eq!(events[2], BattleEvent::Paused);
        assert_eq!(events[3], BattleEvent::EnemyChanged { enemy: Enemy { def: 100.0, res: 10.0 } });
    }
}
