//! The compact, serializable operator data the apps ship with.
//!
//! [`crate::convert`] builds this from the raw game tables once; the Android
//! and PC apps load the result (a few MB of JSON) instead of ~50 MB of tables.

use crate::stages::{EnemyData, Stage};
use dps_core::{AttackProfile, Attributes, AuraWhen, DamageType, ExtraHit, PhaseStats, Reach, TeamEffect};
use serde::{Deserialize, Serialize};

/// Attack intervals never drop below this, however many interval reductions stack.
pub const MIN_INTERVAL: f64 = 0.05;

/// The bundle format [`crate::convert()`] writes. Raised whenever a bundle's
/// contents change, so apps know to convert the tables again.
pub const FORMAT: u32 = 6;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameData {
    /// Bundles written before formats were numbered are format 0.
    #[serde(default)]
    pub format: u32,
    /// Which server the data came from: `en`, `cn`, `jp`, `kr` or `tw`.
    pub server: String,
    pub operators: Vec<OperatorData>,
    /// Stages to pick an enemy from, in the game's order.
    #[serde(default)]
    pub stages: Vec<Stage>,
    #[serde(default)]
    pub enemies: Vec<EnemyData>,
}

impl GameData {
    /// Operators whose id equals `query` or whose name matches it, ignoring case.
    /// An exact name match is returned alone; otherwise names containing the query.
    pub fn search(&self, query: &str) -> Vec<&OperatorData> {
        let q = query.trim().to_lowercase();
        if let Some(op) = self.operators.iter().find(|o| o.id == query.trim()) {
            return vec![op];
        }
        let exact: Vec<_> = self.operators.iter().filter(|o| o.name.to_lowercase() == q).collect();
        if !exact.is_empty() {
            return exact;
        }
        self.operators.iter().filter(|o| o.name.to_lowercase().contains(&q)).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OperatorData {
    pub id: String,
    pub name: String,
    /// 1 to 6 stars.
    pub rarity: u8,
    /// Game class id, e.g. `SNIPER`, `WARRIOR` (Guard), `TANK` (Defender).
    pub profession: String,
    pub sub_profession: String,
    pub damage_type: DamageType,
    /// False for healers and operators that don't attack; their DPS is 0.
    pub deals_damage: bool,
    /// ATK +% a skill starts with from the class trait: Liberators build it
    /// up while no skill is on. Taken as fully built up.
    #[serde(default)]
    pub charged_atk_pct: f64,
    /// The groups the operator is in, by the game's ids: its class, branch,
    /// position (`MELEE`, `RANGED`), rarity (`TIER_3`), nation, group and
    /// team. A teammate's buff for a group reaches those in it.
    #[serde(default)]
    pub groups: Vec<String>,
    /// What the class does for the operator's damage, where that's counted.
    #[serde(default)]
    pub class_trait: Option<TraitData>,
    /// What the operator does for its teammates' damage.
    #[serde(default)]
    pub team: Vec<TeamData>,
    /// One entry per elite phase (E0, E1, E2).
    pub phases: Vec<PhaseStats>,
    /// Stat bonus gained at each potential from 2 to 6 (index 0 is potential 2).
    pub potentials: Vec<Attributes>,
    pub skills: Vec<SkillData>,
    pub modules: Vec<ModuleData>,
    /// Talents that change this operator's damage or buff other operators'
    /// damage, in game order. Talents that only heal, defend or give DP are
    /// left out.
    #[serde(default)]
    pub talents: Vec<TalentData>,
}

impl OperatorData {
    /// What turns a situational class trait on: this number among a
    /// build's `talents_on`, one past the last talent's.
    pub fn trait_switch(&self) -> usize {
        self.talents.len()
    }

    /// The class name shown in game for [`OperatorData::profession`].
    pub fn class_name(&self) -> &str {
        match self.profession.as_str() {
            "PIONEER" => "Vanguard",
            "WARRIOR" => "Guard",
            "TANK" => "Defender",
            "SNIPER" => "Sniper",
            "CASTER" => "Caster",
            "MEDIC" => "Medic",
            "SUPPORT" => "Supporter",
            "SPECIAL" => "Specialist",
            other => other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkillData {
    pub id: String,
    pub name: String,
    pub unlock_elite: u8,
    /// Description at the highest level, with formatting tags removed.
    pub description: String,
    /// Index 0 is level 1; indices 7..=9 are Mastery 1-3.
    pub levels: Vec<SkillLevel>,
}

/// How a skill turns into damage, which decides how the tracker uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillKind {
    /// Lasts `duration` seconds; the skill profile applies while active.
    Timed,
    /// Lasts until its ammo is used; the skill profile applies while active.
    Ammo,
    /// Automatic "next attack" skill, averaged into normal attacks.
    Proc,
    /// Manual instant skill that deals one burst of damage.
    Burst,
    /// Always-on or deploy-triggered effect with no skill activation.
    Passive,
    /// Doesn't change the operator's own damage (heals, DP, shields, ...).
    Utility,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpRecovery {
    /// 1 SP per second.
    Time,
    /// 1 SP per attack.
    Attack,
    /// 1 SP per hit taken.
    Hit,
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkillLevel {
    pub kind: SkillKind,
    /// True if the skill activates by itself when charged.
    pub auto_trigger: bool,
    pub sp_recovery: SpRecovery,
    pub sp_cost: f64,
    pub init_sp: f64,
    /// Seconds; 0 or less for instant, ammo and passive skills.
    pub duration: f64,
    /// Ammo granted by an ammo skill.
    pub ammo: Option<f64>,
    /// Set when the skill makes the operator deal a different damage type.
    pub damage_type: Option<DamageType>,
    pub effects: Effects,
    /// Damage the skill deals besides the operator's attacks.
    #[serde(default)]
    pub extras: Vec<ExtraEffect>,
    /// An instant skill that goes off by itself as the operator is placed.
    #[serde(default)]
    pub on_placing: bool,
    /// The operator doesn't attack while the skill is on.
    #[serde(default)]
    pub no_attack: bool,
    /// The class trait isn't added: the skill's numbers hold it already, or
    /// what the skill deals isn't the operator's own attack.
    #[serde(default)]
    pub trait_in: bool,
    /// Skill parameters that can change damage but aren't modeled. When this
    /// isn't empty, the skill's numbers are approximate.
    pub unhandled: Vec<String>,
}

/// Damage a skill deals besides the operator's attacks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExtraEffect {
    /// Of one hit, as a part of the operator's ATK.
    pub scale: f64,
    /// The operator's own if not set.
    pub damage_type: Option<DamageType>,
    pub hits: f64,
    pub max_targets: f64,
    pub when: ExtraWhen,
}

pub use dps_core::HitWhen as ExtraWhen;

impl SkillLevel {
    /// True when every damage-relevant parameter of this skill is modeled.
    pub fn is_exact(&self) -> bool {
        self.unhandled.is_empty()
    }

    /// The attack profile while this skill applies. `targets` caps how many
    /// enemies a multi-target skill is assumed to hit.
    pub fn apply(&self, base: &AttackProfile, targets: f64) -> AttackProfile {
        AttackProfile {
            damage_type: self.damage_type.unwrap_or(base.damage_type),
            ..self.effects.apply(base, targets)
        }
    }

    /// The hits of [`SkillLevel::extras`], for an operator that attacks like
    /// `skill` (what [`SkillLevel::apply`] gives) while the skill is on.
    pub fn extra_hits(&self, skill: &AttackProfile, targets: f64) -> Vec<ExtraHit> {
        extra_hits(&self.extras, skill, targets)
    }
}

/// The hits of `extras`, for an operator that attacks like `skill`.
pub(crate) fn extra_hits(extras: &[ExtraEffect], skill: &AttackProfile, targets: f64) -> Vec<ExtraHit> {
    extras
        .iter()
        .map(|extra| ExtraHit {
            profile: AttackProfile {
                damage_type: extra.damage_type.unwrap_or(skill.damage_type),
                atk_scale: extra.scale,
                hits_per_attack: extra.hits,
                targets: extra.max_targets.min(targets.max(1.0)),
                crit_chance: 0.0,
                ..skill.clone()
            },
            when: extra.when,
        })
        .collect()
}

/// What an operator's class does for its damage: Hunters' 120% ATK with
/// ammo, a Mech-Accord Caster's drone, Instructors' 120% ATK on enemies
/// they don't block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TraitData {
    /// The game's text for the class.
    pub description: String,
    pub effects: Effects,
    /// Damage that comes with each attack besides the attack itself.
    #[serde(default)]
    pub extras: Vec<ExtraEffect>,
    /// `Always`, or `Situational`: counted only when the player turns it on.
    /// It's switched like one more talent, after the operator's last
    /// ([`OperatorData::trait_switch`]).
    pub when: TalentWhen,
    /// For a situational one, what turning it on says: "The enemy isn't
    /// blocked by this operator".
    #[serde(default)]
    pub asks: String,
}

/// One thing an operator does for its teammates' damage: a talent or a skill
/// that gives them ATK or attack speed, or weakens the enemy for everyone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TeamData {
    /// The talent's or the skill's name.
    pub name: String,
    /// The skill it comes with, as an index into [`OperatorData::skills`]:
    /// it counts only with that skill picked. `None` for a talent.
    pub skill: Option<usize>,
    pub when: AuraWhen,
    pub reach: Reach,
    /// The operator itself gets it too. Mostly not: what its own talents and
    /// skills do for it is in its own numbers already.
    #[serde(default)]
    pub own: bool,
    /// It depends on the fight in a way the player says: it counts only
    /// while the talent of this name is switched on in the build.
    #[serde(default)]
    pub switch: bool,
    /// A talent's versions in the game's order, of which the last unlocked
    /// one counts. A skill's: one per skill level.
    pub versions: Vec<TeamVersion>,
    /// A skill of the operator's that makes a talent's effect stronger
    /// while it's on.
    #[serde(default)]
    pub boost: Option<TeamBoost>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TeamVersion {
    #[serde(default)]
    pub unlock_elite: u8,
    #[serde(default)]
    pub unlock_level: u32,
    /// Lowest potential (1 to 6) with this version.
    #[serde(default)]
    pub potential: u8,
    pub effect: TeamEffect,
    /// Inspiration, as a part of the operator's own ATK.
    #[serde(default)]
    pub inspire_of_atk: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TeamBoost {
    /// Index into [`OperatorData::skills`].
    pub skill: usize,
    /// How many times as strong, at each level of that skill.
    pub by: Vec<f64>,
}

/// Changes to how an operator attacks, read from a skill's or talent's
/// parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    /// `atk`: "+X% ATK".
    pub atk_pct: f64,
    /// Flat ATK added before percentage bonuses ("ATK +30 per enemy defeated").
    pub atk_flat: f64,
    /// `atk_scale`: "deals X% ATK" / "ATK increases to X%".
    pub atk_scale: f64,
    /// `attack_speed`: "+X ASPD".
    pub aspd: f64,
    /// `base_attack_time`: seconds added to the attack interval (negative is faster).
    pub interval_delta: f64,
    /// `times`: hits per attack.
    pub hits: Option<f64>,
    /// `max_target`: most enemies hit per attack.
    pub max_targets: Option<f64>,
    pub def_ignore_pct: f64,
    pub def_ignore_flat: f64,
    pub res_ignore_pct: f64,
    pub res_ignore_flat: f64,
    /// "X% chance to increase ATK to Y%": the chance, and Y as a multiplier.
    pub crit_chance: f64,
    pub crit_scale: f64,
    /// `damage_scale`: "deals X% damage"; multiplies damage after DEF and RES.
    pub damage_mult: f64,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            atk_pct: 0.0,
            atk_flat: 0.0,
            atk_scale: 1.0,
            aspd: 0.0,
            interval_delta: 0.0,
            hits: None,
            max_targets: None,
            def_ignore_pct: 0.0,
            def_ignore_flat: 0.0,
            res_ignore_pct: 0.0,
            res_ignore_flat: 0.0,
            crit_chance: 0.0,
            crit_scale: 1.0,
            damage_mult: 1.0,
        }
    }
}

impl Effects {
    /// True when these effects don't change damage at all.
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// `base` with these effects added. ATK % and ASPD bonuses add up, while
    /// multipliers multiply. `targets` caps how many enemies a multi-target
    /// effect is assumed to hit.
    pub fn apply(&self, base: &AttackProfile, targets: f64) -> AttackProfile {
        let (crit_chance, crit_scale) = if self.crit_chance > 0.0 {
            (self.crit_chance, self.crit_scale)
        } else {
            (base.crit_chance, base.crit_scale)
        };
        AttackProfile {
            atk_pct: base.atk_pct + self.atk_pct,
            flat_atk: base.flat_atk + self.atk_flat,
            atk_scale: base.atk_scale * self.atk_scale,
            aspd: base.aspd + self.aspd,
            base_interval: (base.base_interval + self.interval_delta).max(MIN_INTERVAL),
            hits_per_attack: self.hits.unwrap_or(base.hits_per_attack),
            targets: self.max_targets.map_or(base.targets, |max| max.min(targets.max(1.0))),
            def_ignore_pct: base.def_ignore_pct + self.def_ignore_pct,
            def_ignore_flat: base.def_ignore_flat + self.def_ignore_flat,
            res_ignore_pct: base.res_ignore_pct + self.res_ignore_pct,
            res_ignore_flat: base.res_ignore_flat + self.res_ignore_flat,
            damage_mult: base.damage_mult * self.damage_mult,
            crit_chance,
            crit_scale,
            ..base.clone()
        }
    }
}

/// One talent. Its upgrades unlock with promotion, level and potential, and
/// the last one a build has unlocked is the one that applies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TalentData {
    pub name: String,
    /// In the game's order, which is also the order they take over in.
    pub upgrades: Vec<TalentUpgrade>,
}

impl TalentData {
    /// The version of this talent a build has, or `None` while it's locked.
    pub fn upgrade_for(&self, elite: u8, level: u32, potential: u8) -> Option<&TalentUpgrade> {
        self.upgrades.iter().rev().find(|u| u.is_unlocked(elite, level, potential))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TalentUpgrade {
    pub unlock_elite: u8,
    pub unlock_level: u32,
    /// Lowest potential (1 to 6) with this version.
    pub potential: u8,
    /// The game's text for this version, with formatting tags removed.
    pub description: String,
    pub effects: Effects,
    pub when: TalentWhen,
    /// Parameters that can change damage but aren't modeled. When this isn't
    /// empty, the talent's effect is approximate.
    pub unhandled: Vec<String>,
}

impl TalentUpgrade {
    pub fn is_unlocked(&self, elite: u8, level: u32, potential: u8) -> bool {
        let promoted = elite > self.unlock_elite || (elite == self.unlock_elite && level >= self.unlock_level);
        promoted && potential >= self.potential
    }
}

/// When a talent changes this operator's damage, as read from its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TalentWhen {
    /// All the time.
    Always,
    /// Only while this operator's skill is active.
    DuringSkill,
    /// Only while no skill is active.
    OutsideSkill,
    /// Depends on the fight: the enemy, positions, HP, kills, time on the
    /// field. Counted only when the player turns it on.
    Situational,
    /// Only buffs other operators.
    OthersOnly,
}

impl TalentWhen {
    /// Whether the talent counts (outside skills, during skills). `on` is
    /// whether the player turned it on, which only situational talents need.
    pub fn counts(self, on: bool) -> (bool, bool) {
        match self {
            Self::Always => (true, true),
            Self::OutsideSkill => (true, false),
            Self::DuringSkill => (false, true),
            Self::Situational => (on, on),
            Self::OthersOnly => (false, false),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModuleData {
    pub id: String,
    pub name: String,
    /// Shown in game as e.g. `MAR-X`.
    pub type_name: String,
    pub unlock_elite: u8,
    pub unlock_level: u32,
    /// Stat bonus at module level 1, 2, 3.
    pub levels: Vec<Attributes>,
}
