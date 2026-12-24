//! Turning an operator plus the player's build into a tracker [`OperatorSetup`].

use std::fmt;

use dps_core::{AttackProfile, Attributes, Aura, AuraWhen, Build, OperatorSetup, ProcSkill, TeamEffect};
use serde::{Deserialize, Serialize};

use crate::model::{extra_hits, OperatorData, SkillData, SkillKind, SkillLevel, SpRecovery, TalentUpgrade, TalentWhen, TraitData};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleChoice {
    /// 0-based index into [`OperatorData::modules`].
    pub index: usize,
    /// 1 to 3.
    pub level: u8,
}

/// How the player has built an operator.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildChoice {
    /// 0, 1 or 2.
    pub elite: u8,
    pub level: u32,
    /// 1 to 6.
    pub potential: u8,
    /// 0 to 200, as shown in game.
    pub trust_pct: f64,
    /// 0-based index into [`OperatorData::skills`], or `None` for no skill.
    pub skill: Option<usize>,
    /// 1 to 10; 8, 9 and 10 are Mastery 1-3.
    pub skill_level: u8,
    pub module: Option<ModuleChoice>,
    /// The most enemies a multi-target skill is assumed to hit.
    pub targets: f64,
    /// Situational talents the player has turned on, as 0-based indices into
    /// [`OperatorData::talents`]. Other talents apply by themselves. One past
    /// the last talent turns a situational class trait on
    /// ([`OperatorData::trait_switch`]).
    pub talents_on: Vec<usize>,
}

impl Default for BuildChoice {
    fn default() -> Self {
        Self {
            elite: 0,
            level: 1,
            potential: 1,
            trust_pct: 0.0,
            skill: None,
            skill_level: 1,
            module: None,
            targets: 1.0,
            talents_on: Vec::new(),
        }
    }
}

impl BuildChoice {
    /// Highest elite and level, 100% trust, and the last unlocked skill at its
    /// highest level. Potential 1 and no module, since those vary by account.
    pub fn maxed(op: &OperatorData) -> Self {
        let elite = op.phases.len().saturating_sub(1) as u8;
        let level = op.phases.last().map_or(1, |p| p.max_level);
        let skill = op.skills.iter().rposition(|s| s.unlock_elite <= elite);
        let skill_level = skill.map_or(1, |i| op.skills[i].levels.len() as u8);
        Self { elite, level, potential: 1, trust_pct: 100.0, skill, skill_level, ..Self::default() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BuildError {
    EliteUnavailable { elite: u8, max: u8 },
    LevelOutOfRange { level: u32, max: u32 },
    PotentialOutOfRange(u8),
    SkillUnavailable { index: usize, count: usize },
    SkillLocked { index: usize, needs_elite: u8 },
    SkillLevelOutOfRange { level: u8, max: u8 },
    ModuleUnavailable { index: usize, count: usize },
    ModuleLocked { needs_elite: u8, needs_level: u32 },
    ModuleLevelOutOfRange { level: u8, max: u8 },
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EliteUnavailable { elite, max } => write!(f, "elite {elite} isn't available (max is {max})"),
            Self::LevelOutOfRange { level, max } => write!(f, "level {level} is out of range (1 to {max})"),
            Self::PotentialOutOfRange(p) => write!(f, "potential {p} is out of range (1 to 6)"),
            Self::SkillUnavailable { index, count } => {
                write!(f, "skill {} doesn't exist (operator has {count})", index + 1)
            }
            Self::SkillLocked { index, needs_elite } => {
                write!(f, "skill {} unlocks at elite {needs_elite}", index + 1)
            }
            Self::SkillLevelOutOfRange { level, max } => {
                write!(f, "skill level {level} is out of range (1 to {max})")
            }
            Self::ModuleUnavailable { index, count } => {
                write!(f, "module {} doesn't exist (operator has {count})", index + 1)
            }
            Self::ModuleLocked { needs_elite, needs_level } => {
                write!(f, "module unlocks at elite {needs_elite} level {needs_level}")
            }
            Self::ModuleLevelOutOfRange { level, max } => {
                write!(f, "module level {level} is out of range (1 to {max})")
            }
        }
    }
}

impl std::error::Error for BuildError {}

impl OperatorData {
    /// Base stats for a build, before battle buffs.
    pub fn stats(&self, c: &BuildChoice) -> Result<Attributes, BuildError> {
        let phase = self.phases.get(usize::from(c.elite)).ok_or(BuildError::EliteUnavailable {
            elite: c.elite,
            max: self.phases.len().saturating_sub(1) as u8,
        })?;
        if c.level == 0 || c.level > phase.max_level {
            return Err(BuildError::LevelOutOfRange { level: c.level, max: phase.max_level });
        }
        if !(1..=6).contains(&c.potential) {
            return Err(BuildError::PotentialOutOfRange(c.potential));
        }
        let potential = self
            .potentials
            .iter()
            .take(usize::from(c.potential - 1))
            .fold(Attributes::default(), |acc, p| acc + *p);
        let module = match c.module {
            Some(m) => self.module_bonus(c, m)?,
            None => Attributes::default(),
        };
        Ok(phase.resolve(&Build { level: c.level, trust_pct: c.trust_pct, potential, module }))
    }

    fn module_bonus(&self, c: &BuildChoice, m: ModuleChoice) -> Result<Attributes, BuildError> {
        let module = self
            .modules
            .get(m.index)
            .ok_or(BuildError::ModuleUnavailable { index: m.index, count: self.modules.len() })?;
        let unlocked = c.elite > module.unlock_elite
            || (c.elite == module.unlock_elite && c.level >= module.unlock_level);
        if !unlocked {
            return Err(BuildError::ModuleLocked {
                needs_elite: module.unlock_elite,
                needs_level: module.unlock_level,
            });
        }
        module
            .levels
            .get(usize::from(m.level).wrapping_sub(1))
            .copied()
            .ok_or(BuildError::ModuleLevelOutOfRange { level: m.level, max: module.levels.len() as u8 })
    }

    /// The chosen skill and level, if any.
    pub fn chosen_skill(&self, c: &BuildChoice) -> Result<Option<(&SkillData, &SkillLevel)>, BuildError> {
        let Some(index) = c.skill else { return Ok(None) };
        let skill = self
            .skills
            .get(index)
            .ok_or(BuildError::SkillUnavailable { index, count: self.skills.len() })?;
        if c.elite < skill.unlock_elite {
            return Err(BuildError::SkillLocked { index, needs_elite: skill.unlock_elite });
        }
        let level = skill
            .levels
            .get(usize::from(c.skill_level).wrapping_sub(1))
            .ok_or(BuildError::SkillLevelOutOfRange { level: c.skill_level, max: skill.levels.len() as u8 })?;
        Ok(Some((skill, level)))
    }

    /// Each talent's unlocked version for this build, by index into
    /// [`OperatorData::talents`]. Locked talents are left out.
    pub fn unlocked_talents(&self, c: &BuildChoice) -> impl Iterator<Item = (usize, &TalentUpgrade)> {
        let (elite, level, potential) = (c.elite, c.level, c.potential);
        self.talents
            .iter()
            .enumerate()
            .filter_map(move |(i, t)| t.upgrade_for(elite, level, potential).map(|u| (i, u)))
    }

    /// Everything the live tracker needs for this operator and build.
    pub fn setup(&self, c: &BuildChoice) -> Result<OperatorSetup, BuildError> {
        let stats = self.stats(c)?;
        let base = AttackProfile {
            damage_type: self.damage_type,
            base_atk: stats.atk,
            base_interval: stats.base_attack_time,
            aspd: stats.attack_speed,
            ..AttackProfile::default()
        };

        // Talents: `normal` is how the operator attacks with no skill active,
        // `skill_base` the starting point while a skill is active.
        let (mut normal, mut skill_base) = (base.clone(), base);
        skill_base.atk_pct += self.charged_atk_pct;
        for (i, talent) in self.unlocked_talents(c) {
            let (outside_skill, during_skill) = talent.when.counts(c.talents_on.contains(&i));
            if outside_skill {
                normal = talent.effects.apply(&normal, c.targets);
            }
            if during_skill {
                skill_base = talent.effects.apply(&skill_base, c.targets);
            }
        }

        // The class trait comes on top, except in a skill whose numbers
        // hold it already.
        let class = self.counted_trait(c);
        let with_trait = |profile: &AttackProfile| class.map_or_else(|| profile.clone(), |t| t.effects.apply(profile, c.targets));
        let chosen = self.chosen_skill(c)?;
        let trait_in = chosen.is_some_and(|(_, level)| level.trait_in);
        let plain_normal = normal.clone();
        let normal = with_trait(&normal);
        if !trait_in {
            skill_base = with_trait(&skill_base);
        }

        let mut setup = OperatorSetup {
            id: self.id.clone(),
            name: self.name.clone(),
            normal,
            skill: skill_base.clone(),
            groups: self.groups.clone(),
            ..OperatorSetup::default()
        };

        if let Some((_, level)) = chosen {
            let mut on = level.apply(&skill_base, c.targets);
            setup.extras = level.extra_hits(&on, c.targets);
            if let Some(class) = class.filter(|_| !trait_in && !level.no_attack) {
                setup.extras.extend(extra_hits(&class.extras, &on, c.targets));
            }
            if level.kind == SkillKind::Ammo {
                setup.groups.push("ammo".to_owned());
            }
            if level.no_attack {
                on.damage_mult = 0.0;
            }
            match level.kind {
                SkillKind::Timed | SkillKind::Ammo | SkillKind::Passive => {
                    setup.skill = on;
                    // One without a time limit never turns on, so like normal
                    // attacks it isn't counted.
                    if level.kind == SkillKind::Passive && level.duration > 0.0 {
                        setup.passive_for = Some(level.duration);
                    }
                }
                SkillKind::Proc => {
                    // Attack-charged: the skill fires on the attack after `sp_cost`
                    // charging attacks. Time-charged: roughly once per `sp_cost` seconds.
                    let every = match level.sp_recovery {
                        SpRecovery::Attack => level.sp_cost + 1.0,
                        _ => level.sp_cost / setup.normal.attack_interval() + 1.0,
                    };
                    let profile = level.apply(if trait_in { &plain_normal } else { &setup.normal }, c.targets);
                    setup.proc_skill = Some(ProcSkill { profile, every_attacks: every.max(1.0) });
                }
                SkillKind::Burst => {
                    setup.burst = Some(on);
                    setup.burst_on_placing = level.on_placing;
                }
                SkillKind::Utility => {}
            }
        }
        if !self.deals_damage {
            // Healers and such: only what their skills deal besides attacks.
            let attacks = [Some(&mut setup.normal), Some(&mut setup.skill), setup.burst.as_mut(), setup.proc_skill.as_mut().map(|p| &mut p.profile)];
            for profile in attacks.into_iter().flatten() {
                profile.damage_mult = 0.0;
            }
        }
        setup.auras = self.auras(c, &setup);
        Ok(setup)
    }

    /// The class trait, if this build counts it: one that always holds, or
    /// a situational one the player turned on.
    pub fn counted_trait(&self, c: &BuildChoice) -> Option<&TraitData> {
        self.class_trait.as_ref().filter(|t| match t.when {
            TalentWhen::Always => true,
            TalentWhen::Situational => c.talents_on.contains(&self.trait_switch()),
            _ => false,
        })
    }

    /// What this build does for its teammates' damage.
    fn auras(&self, c: &BuildChoice, setup: &OperatorSetup) -> Vec<Aura> {
        let level = usize::from(c.skill_level).wrapping_sub(1);
        let mut auras = Vec::new();
        for team in &self.team {
            let version = match team.skill {
                Some(skill) if c.skill == Some(skill) => team.versions.get(level),
                Some(_) => None,
                None => team.versions.iter().rev().find(|v| {
                    let promoted = c.elite > v.unlock_elite || (c.elite == v.unlock_elite && c.level >= v.unlock_level);
                    promoted && c.potential >= v.potential
                }),
            };
            let Some(version) = version else { continue };
            // One that depends on the fight counts when the player says so.
            let on = !team.switch || {
                let talent = self.talents.iter().position(|t| t.name == team.name);
                talent.is_some_and(|index| c.talents_on.contains(&index))
            };
            // Inspiration is a part of the ATK the operator has by itself.
            let effect = TeamEffect { inspire: version.inspire_of_atk * setup.normal.final_atk(), ..version.effect };
            let aura = Aura { name: team.name.clone(), when: team.when, reach: team.reach.clone(), own: team.own, effect };
            // A skill that makes it stronger does so while it's on, and
            // brings about what it depends on by itself.
            let boost = team.boost.as_ref().filter(|b| c.skill == Some(b.skill)).and_then(|b| b.by.get(level));
            if let Some(&by) = boost {
                auras.push(Aura { when: AuraWhen::Skill, effect: effect.times(by), ..aura.clone() });
            }
            if on {
                auras.push(aura);
            }
        }
        auras
    }
}
