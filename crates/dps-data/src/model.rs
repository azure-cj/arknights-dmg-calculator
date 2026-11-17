//! The compact, serializable operator data the apps ship with.
//!
//! [`crate::convert`] builds this from the raw game tables once; the Android
//! and PC apps load the result (a few MB of JSON) instead of ~50 MB of tables.

use dps_core::{AttackProfile, Attributes, DamageType, PhaseStats};
use serde::{Deserialize, Serialize};

/// Attack intervals never drop below this, however many interval reductions stack.
pub const MIN_INTERVAL: f64 = 0.05;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameData {
    /// Which server the data came from: `en`, `cn`, `jp`, `kr` or `tw`.
    pub server: String,
    pub operators: Vec<OperatorData>,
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
    /// One entry per elite phase (E0, E1, E2).
    pub phases: Vec<PhaseStats>,
    /// Stat bonus gained at each potential from 2 to 6 (index 0 is potential 2).
    pub potentials: Vec<Attributes>,
    pub skills: Vec<SkillData>,
    pub modules: Vec<ModuleData>,
}

impl OperatorData {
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
    pub effects: SkillEffects,
    /// Skill parameters that can change damage but aren't modeled. When this
    /// isn't empty, the skill's numbers are approximate.
    pub unhandled: Vec<String>,
}

impl SkillLevel {
    /// True when every damage-relevant parameter of this skill is modeled.
    pub fn is_exact(&self) -> bool {
        self.unhandled.is_empty() && self.kind != SkillKind::Passive
    }

    /// The attack profile while this skill applies. `targets` caps how many
    /// enemies a multi-target skill is assumed to hit.
    pub fn apply(&self, base: &AttackProfile, targets: f64) -> AttackProfile {
        let e = &self.effects;
        AttackProfile {
            damage_type: self.damage_type.unwrap_or(base.damage_type),
            atk_pct: base.atk_pct + e.atk_pct,
            atk_scale: base.atk_scale * e.atk_scale,
            aspd: base.aspd + e.aspd,
            base_interval: (base.base_interval + e.interval_delta).max(MIN_INTERVAL),
            hits_per_attack: e.hits.unwrap_or(base.hits_per_attack),
            targets: e.max_targets.map_or(base.targets, |max| max.min(targets.max(1.0))),
            def_ignore_pct: base.def_ignore_pct + e.def_ignore_pct,
            def_ignore_flat: base.def_ignore_flat + e.def_ignore_flat,
            res_ignore_pct: base.res_ignore_pct + e.res_ignore_pct,
            res_ignore_flat: base.res_ignore_flat + e.res_ignore_flat,
            ..base.clone()
        }
    }
}

/// The modeled parts of a skill, read from its parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillEffects {
    /// `atk`: "+X% ATK".
    pub atk_pct: f64,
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
}

impl Default for SkillEffects {
    fn default() -> Self {
        Self {
            atk_pct: 0.0,
            atk_scale: 1.0,
            aspd: 0.0,
            interval_delta: 0.0,
            hits: None,
            max_targets: None,
            def_ignore_pct: 0.0,
            def_ignore_flat: 0.0,
            res_ignore_pct: 0.0,
            res_ignore_flat: 0.0,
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
