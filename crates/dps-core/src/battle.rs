//! Live battle tracker.
//!
//! The screen recognizer (on Android or PC) turns frames into [`BattleEvent`]s
//! and calls [`Battle::tick`] with the real time since the last frame. The
//! tracker keeps a game clock that respects 2x speed and pause, and adds up
//! what each operator deals while its skill is on. Normal attacks aren't
//! counted: nothing on screen says whether an operator has anyone to hit. The overlay renders [`Battle::snapshot`].

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::damage::{AttackProfile, Enemy};
use crate::team::{self, Aura, Member};

/// One squad member, with damage profiles already built from game data.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OperatorSetup {
    pub id: String,
    pub name: String,
    pub normal: AttackProfile,
    /// Used while a timed or ammo skill is active.
    pub skill: AttackProfile,
    /// Damage the skill deals besides the operator's attacks.
    #[serde(default)]
    pub extras: Vec<ExtraHit>,
    /// A skill that turns itself on when the operator is placed: for how
    /// many seconds.
    #[serde(default)]
    pub passive_for: Option<f64>,
    /// The instant skill goes off by itself as the operator is placed.
    #[serde(default)]
    pub burst_on_placing: bool,
    /// An automatic "next attack" skill (Power Strike, Double Tap). Each use
    /// deals `profile` once; it goes off when there's someone to hit.
    #[serde(default)]
    pub proc_skill: Option<ProcSkill>,
    /// A manual instant skill. Activating it deals this attack once instead
    /// of switching to the skill profile.
    #[serde(default)]
    pub burst: Option<AttackProfile>,
    /// The groups this operator is in, by the game's names for them: its
    /// class, branch, faction and so on. An ally's aura for a group reaches it.
    #[serde(default)]
    pub groups: Vec<String>,
    /// What this operator does for the others' damage.
    #[serde(default)]
    pub auras: Vec<Aura>,
}

/// Damage a skill deals besides the operator's attacks: a blast, damage over
/// time, a second hit of another kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExtraHit {
    /// `hits_per_attack` hits on `targets` enemies each time.
    pub profile: AttackProfile,
    pub when: HitWhen,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitWhen {
    /// With each of the operator's attacks.
    Attack,
    /// Each time this many seconds pass.
    Every(f64),
    /// Once, as the skill starts.
    Start,
    /// Once, as the skill ends.
    End,
}

/// One volley of a profile: all its hits on all its targets.
fn volley(profile: &AttackProfile, enemy: &Enemy) -> f64 {
    profile.hit_damage(enemy) * profile.hits_per_attack * profile.targets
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
        let extra = self.extras.iter().map(|extra| {
            let every = match extra.when {
                HitWhen::Attack => self.skill.attack_interval(),
                HitWhen::Every(seconds) => seconds,
                HitWhen::Start | HitWhen::End => return 0.0,
            };
            if every > 0.0 { volley(&extra.profile, enemy) / every } else { 0.0 }
        });
        self.skill.dps(enemy) + extra.sum::<f64>()
    }

    /// What the skill deals at once as it starts, or as it ends, besides
    /// [`OperatorSetup::burst_damage`].
    pub fn once_damage(&self, when: HitWhen, enemy: &Enemy) -> f64 {
        self.extras.iter().filter(|extra| extra.when == when).map(|extra| volley(&extra.profile, enemy)).sum()
    }

    /// Damage of one use of an instant or next-attack skill, if this
    /// operator has one.
    pub fn burst_damage(&self, enemy: &Enemy) -> Option<f64> {
        let profile = self.burst.as_ref().or(self.proc_skill.as_ref().map(|p| &p.profile))?;
        // It's one attack, so what comes with each attack comes once.
        let extra = [HitWhen::Start, HitWhen::Attack, HitWhen::End].map(|when| self.once_damage(when, enemy));
        Some(volley(profile, enemy) + extra.iter().sum::<f64>())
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
    /// The skill can't be watched any more; it may still be on. Counted as
    /// off from here, without what it would deal at its end.
    SkillLost { op: String },
    /// A skill that was lost is still on. What it deals as it starts has
    /// been counted.
    SkillFound { op: String },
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
    /// On the field without a break, in the game's seconds.
    since_placed: f64,
}

impl OperatorState {
    fn skill_on(&self) -> bool {
        self.deployed && (self.skill_active || self.passive_left() > 0.0)
    }

    /// How much longer a passive skill is on, in the game's seconds.
    fn passive_left(&self) -> f64 {
        match self.setup.passive_for {
            Some(seconds) => (seconds - self.since_placed).max(0.0),
            None => 0.0,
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
    /// 0 while no skill is on.
    pub live_dps: f64,
    pub total_damage: f64,
    /// Damage per second of the time the skill was on.
    pub average_dps: f64,
    pub time_deployed: f64,
    pub time_skill: f64,
    /// Times an instant or next-attack skill was used.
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
    /// What operators are doing for each other's damage right now, each as
    /// "operator: talent or skill".
    #[serde(default)]
    pub auras: Vec<String>,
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
                since_placed: 0.0,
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
        let (views, _) = self.views();
        for (op, (setup, enemy)) in self.ops.iter_mut().zip(&views).filter(|(op, _)| op.deployed) {
            // A passive skill can run out in the middle of the step.
            let on = if op.skill_active { dt } else { dt.min(op.passive_left()) };
            if on > 0.0 {
                op.total_damage += setup.skill_dps(enemy) * on;
                op.time_skill += on;
            }
            op.time_deployed += dt;
            op.since_placed += dt;
        }
    }

    /// Apply an event at the current time. Call [`Battle::tick`] first so
    /// time up to the event is counted with the old state.
    ///
    /// Repeated detections are harmless: deploying a deployed operator or
    /// ending a skill that isn't active does nothing.
    pub fn apply(&mut self, event: BattleEvent) -> Result<(), BattleError> {
        match event {
            BattleEvent::Deployed { op } => {
                let (setup, enemy) = self.view(&op)?;
                let s = self.op_mut(&op)?;
                if !s.deployed {
                    s.since_placed = 0.0;
                    if setup.passive_for.is_some() {
                        s.total_damage += setup.once_damage(HitWhen::Start, &enemy);
                    }
                    if setup.burst_on_placing {
                        s.total_damage += setup.burst_damage(&enemy).unwrap_or(0.0);
                        s.bursts += 1;
                    }
                }
                s.deployed = true;
            }
            BattleEvent::Retreated { op } => {
                let s = self.op_mut(&op)?;
                s.deployed = false;
                s.skill_active = false;
            }
            BattleEvent::SkillStarted { op } => {
                let (setup, enemy) = self.view(&op)?;
                let s = self.op_mut(&op)?;
                if !s.deployed {
                    return Err(BattleError::NotDeployed(op));
                }
                if setup.burst_on_placing {
                    // It went off with the placing.
                } else if let Some(damage) = setup.burst_damage(&enemy) {
                    s.total_damage += damage;
                    s.bursts += 1;
                } else {
                    // Seen starting twice, it still starts once.
                    // One that starts with the placing has done so.
                    if !s.skill_active && setup.passive_for.is_none() {
                        s.total_damage += setup.once_damage(HitWhen::Start, &enemy);
                    }
                    s.skill_active = true;
                }
            }
            BattleEvent::SkillEnded { op } => {
                let (setup, enemy) = self.view(&op)?;
                let s = self.op_mut(&op)?;
                if std::mem::take(&mut s.skill_active) {
                    s.total_damage += setup.once_damage(HitWhen::End, &enemy);
                }
            }
            BattleEvent::SkillLost { op } => self.op_mut(&op)?.skill_active = false,
            BattleEvent::SkillFound { op } => {
                let s = self.op_mut(&op)?;
                if !s.deployed {
                    return Err(BattleError::NotDeployed(op));
                }
                // One that's over at once isn't on.
                s.skill_active = s.setup.burst.is_none() && s.setup.proc_skill.is_none();
            }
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

    /// Works the numbers out from other profiles from here on, for the
    /// operators named in `setups`. What was counted stays.
    pub fn set_setups(&mut self, setups: &[OperatorSetup]) {
        for op in &mut self.ops {
            if let Some(setup) = setups.iter().find(|setup| setup.id == op.setup.id) {
                op.setup = setup.clone();
            }
        }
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

    /// Every operator's setup and the enemy it hits, with what the others
    /// are doing for it right now counted in; and what that is.
    fn views(&self) -> (Vec<(OperatorSetup, Enemy)>, Vec<String>) {
        let squad: Vec<Member> =
            self.ops.iter().map(|op| Member { setup: &op.setup, on_field: op.deployed, skill_on: op.skill_on() }).collect();
        team::views(&squad, &self.enemy)
    }

    /// One operator's.
    fn view(&self, id: &str) -> Result<(OperatorSetup, Enemy), BattleError> {
        let at = self.ops.iter().position(|op| op.setup.id == id).ok_or_else(|| BattleError::UnknownOperator(id.to_owned()))?;
        Ok(self.views().0.swap_remove(at))
    }

    pub fn snapshot(&self) -> BattleSnapshot {
        let (views, auras) = self.views();
        let operators: Vec<OperatorSnapshot> = self
            .ops
            .iter()
            .zip(&views)
            .map(|(op, (setup, enemy))| OperatorSnapshot {
                id: op.setup.id.clone(),
                name: op.setup.name.clone(),
                deployed: op.deployed,
                skill_active: op.skill_on(),
                live_dps: if op.skill_on() { setup.skill_dps(enemy) } else { 0.0 },
                total_damage: op.total_damage,
                average_dps: if op.time_skill > 0.0 { op.total_damage / op.time_skill } else { 0.0 },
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
            auras,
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

    fn skill_on(id: &str) -> BattleEvent {
        BattleEvent::SkillStarted { op: id.into() }
    }

    /// The guard on the field with its skill on.
    fn guard_fighting() -> Battle {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.apply(skill_on("guard")).unwrap();
        b
    }

    #[test]
    fn only_a_skill_that_is_on_counts() {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.tick(10.0);
        let s = b.snapshot();
        assert_eq!((op(&s, "guard").total_damage, op(&s, "guard").live_dps), (0.0, 0.0));
        assert!(close(op(&s, "guard").time_deployed, 10.0));
        b.apply(skill_on("guard")).unwrap();
        b.tick(10.0);
        let s = b.snapshot();
        assert!(close(op(&s, "guard").total_damage, 12000.0));
        assert!(close(op(&s, "guard").live_dps, 1200.0));
        assert_eq!((op(&s, "caster").total_damage, op(&s, "caster").live_dps), (0.0, 0.0));
    }

    #[test]
    fn a_skill_that_starts_with_the_placing_counts_for_its_time() {
        let mut g = guard();
        g.passive_for = Some(3.0);
        let blast = AttackProfile { base_atk: 300.0, ..Default::default() };
        g.extras = vec![ExtraHit { profile: blast, when: HitWhen::Start }];
        let mut b = Battle::new(ENEMY, vec![g]);
        for placed in 1..=2 {
            b.apply(deployed("guard")).unwrap();
            assert!(op(&b.snapshot(), "guard").skill_active);
            b.tick(2.0);
            // Seen again, or its bar seen running: nothing starts over.
            b.apply(deployed("guard")).unwrap();
            b.apply(skill_on("guard")).unwrap();
            b.apply(BattleEvent::SkillEnded { op: "guard".into() }).unwrap();
            b.tick(2.0);
            assert!(!op(&b.snapshot(), "guard").skill_active);
            assert!(close(op(&b.snapshot(), "guard").total_damage, (3600.0 + 100.0) * placed as f64));
            b.apply(BattleEvent::Retreated { op: "guard".into() }).unwrap();
        }
    }

    #[test]
    fn a_blast_on_placing_counts_once_each_time() {
        let mut g = guard();
        g.burst = Some(g.skill.clone());
        g.burst_on_placing = true;
        let mut b = Battle::new(ENEMY, vec![g]);
        for placed in 1..=2 {
            b.apply(deployed("guard")).unwrap();
            b.apply(deployed("guard")).unwrap();
            b.apply(skill_on("guard")).unwrap();
            b.tick(5.0);
            assert!(close(op(&b.snapshot(), "guard").total_damage, 1200.0 * placed as f64));
            assert!(!op(&b.snapshot(), "guard").skill_active);
            b.apply(BattleEvent::Retreated { op: "guard".into() }).unwrap();
        }
    }

    #[test]
    fn a_skill_out_of_sight_stops_without_its_end() {
        let mut g = guard();
        g.extras = vec![ExtraHit { profile: g.skill.clone(), when: HitWhen::End }];
        let mut b = Battle::new(ENEMY, vec![g]);
        b.apply(deployed("guard")).unwrap();
        b.apply(skill_on("guard")).unwrap();
        b.apply(BattleEvent::SkillLost { op: "guard".into() }).unwrap();
        b.tick(5.0);
        assert_eq!(op(&b.snapshot(), "guard").total_damage, 0.0);
    }

    #[test]
    fn a_skill_found_again_goes_on_without_starting_twice() {
        let hit = |atk: f64, when| ExtraHit { profile: AttackProfile { base_atk: atk + ENEMY.def, ..Default::default() }, when };
        let mut g = guard();
        // The guard attacks once a second for 1200, and opens with 1000.
        g.extras = vec![hit(1000.0, HitWhen::Start)];
        let mut b = Battle::new(ENEMY, vec![g]);
        assert_eq!(b.apply(BattleEvent::SkillFound { op: "guard".into() }), Err(BattleError::NotDeployed("guard".into())));
        b.apply(deployed("guard")).unwrap();
        b.apply(skill_on("guard")).unwrap();
        b.tick(1.0);
        b.apply(BattleEvent::SkillLost { op: "guard".into() }).unwrap();
        b.tick(3.0);
        b.apply(BattleEvent::SkillFound { op: "guard".into() }).unwrap();
        b.tick(2.0);
        // Three seconds in sight, and the opening once.
        assert!(close(op(&b.snapshot(), "guard").total_damage, 1000.0 + 3.0 * 1200.0));
        assert!(op(&b.snapshot(), "guard").skill_active);
    }

    #[test]
    fn a_teammates_skill_counts_while_it_is_on() {
        use crate::team::{Aura, AuraWhen, Reach, TeamEffect};
        // The caster's skill gives the others ATK +50%, and takes 100 off the enemy's DEF.
        let mut c = caster();
        let aura = |reach, effect| Aura { name: "Song".into(), when: AuraWhen::Skill, reach, own: false, effect };
        c.auras = vec![
            aura(Reach::Allies, TeamEffect { atk_pct: 0.5, ..TeamEffect::default() }),
            aura(Reach::Enemy, TeamEffect { def_flat: 100.0, ..TeamEffect::default() }),
        ];
        let mut b = Battle::new(ENEMY, vec![guard(), c]);
        b.apply(deployed("guard")).unwrap();
        b.apply(deployed("caster")).unwrap();
        b.apply(skill_on("guard")).unwrap();
        b.tick(1.0);
        assert!(close(op(&b.snapshot(), "guard").total_damage, 1200.0));
        assert!(b.snapshot().auras.is_empty());

        b.apply(skill_on("caster")).unwrap();
        // 700 * 1.5 * 2.0 - (200 - 100) = 2000 a hit.
        assert!(close(op(&b.snapshot(), "guard").live_dps, 2000.0));
        assert_eq!(b.snapshot().auras, ["Caster: Song", "Caster: Song"]);
        // Its own attacks are as they were.
        assert!(close(op(&b.snapshot(), "caster").live_dps, 200.0));
        b.tick(1.0);
        assert!(close(op(&b.snapshot(), "guard").total_damage, 1200.0 + 2000.0));

        // It ends with the skill, and with the caster leaving.
        b.apply(BattleEvent::SkillEnded { op: "caster".into() }).unwrap();
        assert!(close(op(&b.snapshot(), "guard").live_dps, 1200.0));
        b.apply(skill_on("caster")).unwrap();
        b.apply(BattleEvent::Retreated { op: "caster".into() }).unwrap();
        b.tick(1.0);
        assert!(close(op(&b.snapshot(), "guard").total_damage, 1200.0 + 2000.0 + 1200.0));
    }

    #[test]
    fn a_skills_extra_damage_comes_when_it_should() {
        let hit = |atk: f64, when| ExtraHit { profile: AttackProfile { base_atk: atk + ENEMY.def, ..Default::default() }, when };
        let mut g = guard();
        // The guard attacks once a second for 1200.
        g.extras = vec![hit(100.0, HitWhen::Attack), hit(90.0, HitWhen::Every(0.5)), hit(1000.0, HitWhen::Start), hit(5000.0, HitWhen::End)];
        let mut b = Battle::new(ENEMY, vec![g]);
        b.apply(deployed("guard")).unwrap();
        b.apply(skill_on("guard")).unwrap();
        b.apply(skill_on("guard")).unwrap();
        assert!(close(op(&b.snapshot(), "guard").total_damage, 1000.0));
        assert!(close(op(&b.snapshot(), "guard").live_dps, 1200.0 + 100.0 + 180.0));
        b.tick(10.0);
        b.apply(BattleEvent::SkillEnded { op: "guard".into() }).unwrap();
        b.apply(BattleEvent::SkillEnded { op: "guard".into() }).unwrap();
        assert!(close(op(&b.snapshot(), "guard").total_damage, 1000.0 + 14800.0 + 5000.0));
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
        let mut b = guard_fighting();
        b.apply(BattleEvent::SpeedChanged { speed: 2.0 }).unwrap();
        b.tick(5.0);
        let s = b.snapshot();
        assert!(close(s.game_time, 10.0));
        assert!(close(op(&s, "guard").total_damage, 12000.0));
        // DPS is per game second, so it doesn't change with speed.
        assert!(close(op(&s, "guard").live_dps, 1200.0));
    }

    #[test]
    fn pause_stops_the_clock() {
        let mut b = guard_fighting();
        b.tick(2.0);
        b.apply(BattleEvent::Paused).unwrap();
        b.tick(30.0);
        b.apply(BattleEvent::Resumed).unwrap();
        b.tick(1.0);
        let s = b.snapshot();
        assert!(close(s.game_time, 3.0));
        assert!(close(op(&s, "guard").total_damage, 3600.0));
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

        // Redeploying continues from the previous total, once a skill is on.
        b.apply(deployed("guard")).unwrap();
        b.tick(1.0);
        assert!(close(op(&b.snapshot(), "guard").total_damage, 1200.0));
        b.apply(skill_on("guard")).unwrap();
        b.tick(1.0);
        assert!(close(op(&b.snapshot(), "guard").total_damage, 2400.0));
    }

    #[test]
    fn a_next_attack_skill_counts_each_time_it_goes_off() {
        let mut g = guard();
        g.proc_skill = Some(ProcSkill { profile: g.skill.clone(), every_attacks: 5.0 });
        // Averaged over all attacks: (4 * 500 + 1200) / 5 = 640.
        assert!(close(g.normal_dps(&ENEMY), 640.0));
        let mut b = Battle::new(ENEMY, vec![g]);
        b.apply(deployed("guard")).unwrap();
        for _ in 0..3 {
            b.tick(5.0);
            b.apply(skill_on("guard")).unwrap();
            b.apply(BattleEvent::SkillEnded { op: "guard".into() }).unwrap();
        }
        let s = b.snapshot();
        assert_eq!(op(&s, "guard").bursts, 3);
        assert!(close(op(&s, "guard").total_damage, 3600.0));
    }

    #[test]
    fn burst_skill_deals_damage_once_without_activating() {
        let mut g = guard();
        g.burst = Some(AttackProfile { hits_per_attack: 3.0, ..g.skill.clone() });
        let with = |when| ExtraHit { profile: AttackProfile { base_atk: 300.0, ..Default::default() }, when };
        g.extras = vec![with(HitWhen::Start), with(HitWhen::Attack), with(HitWhen::End)];
        let mut b = Battle::new(ENEMY, vec![g]);
        b.apply(deployed("guard")).unwrap();
        b.apply(BattleEvent::SkillStarted { op: "guard".into() }).unwrap();
        let s = b.snapshot();
        let g = op(&s, "guard");
        assert!(!g.skill_active);
        assert_eq!(g.bursts, 1);
        assert!(close(g.total_damage, 3900.0)); // 3 hits of 1200, 3 of 100
        assert_eq!(g.live_dps, 0.0);
    }

    #[test]
    fn team_totals_sum_operators() {
        let mut b = guard_fighting();
        b.apply(deployed("caster")).unwrap();
        b.apply(skill_on("caster")).unwrap();
        b.tick(4.0);
        let s = b.snapshot();
        assert!(close(s.team_live_dps, 1400.0));
        assert!(close(s.team_total_damage, 4.0 * (1400.0)));
    }

    #[test]
    fn other_profiles_count_from_then_on() {
        let mut b = Battle::new(ENEMY, vec![guard()]);
        b.apply(deployed("guard")).unwrap();
        b.apply(skill_on("guard")).unwrap();
        b.tick(1.0);
        let before = op(&b.snapshot(), "guard").total_damage;
        let mut two = guard();
        two.skill.targets = 2.0;
        b.set_setups(&[OperatorSetup { id: "nobody".into(), ..guard() }, two]);
        b.tick(1.0);
        assert!(before > 0.0);
        assert!(close(op(&b.snapshot(), "guard").total_damage, before * 3.0));
    }

    #[test]
    fn changing_enemy_changes_live_dps() {
        let mut b = guard_fighting();
        b.apply(BattleEvent::EnemyChanged { enemy: Enemy { def: 600.0, res: 0.0 } }).unwrap();
        assert!(close(op(&b.snapshot(), "guard").live_dps, 800.0));
    }

    #[test]
    fn repeated_detections_are_harmless() {
        let mut b = battle();
        b.apply(deployed("guard")).unwrap();
        b.apply(deployed("guard")).unwrap();
        b.apply(BattleEvent::SkillEnded { op: "guard".into() }).unwrap();
        b.apply(skill_on("guard")).unwrap();
        b.apply(BattleEvent::Retreated { op: "caster".into() }).unwrap();
        b.tick(1.0);
        assert!(close(b.snapshot().team_total_damage, 1200.0));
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
