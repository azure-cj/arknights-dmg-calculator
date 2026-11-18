//! The numbers the screens show for one operator and build. Mirrors what
//! `akdata show` prints.

use dps_core::{DamageType, Enemy};
use dps_data::{BuildChoice, OperatorData, SkillKind, SkillLevel, SpRecovery};
use serde::Serialize;

/// One search result.
#[derive(Serialize)]
pub struct OpSummary {
    pub id: String,
    pub name: String,
    pub rarity: u8,
    pub class: String,
    pub damage_type: DamageType,
}

impl From<&OperatorData> for OpSummary {
    fn from(op: &OperatorData) -> Self {
        Self {
            id: op.id.clone(),
            name: op.name.clone(),
            rarity: op.rarity,
            class: op.class_name().into(),
            damage_type: op.damage_type,
        }
    }
}

/// Everything the build sheet offers for an operator.
#[derive(Serialize)]
pub struct OpDetail {
    pub id: String,
    pub name: String,
    pub rarity: u8,
    pub class: String,
    pub damage_type: DamageType,
    pub deals_damage: bool,
    /// Highest level at each elite (index 0 is E0).
    pub max_levels: Vec<u32>,
    pub skills: Vec<SkillInfo>,
    pub modules: Vec<ModuleInfo>,
}

#[derive(Serialize)]
pub struct SkillInfo {
    pub name: String,
    pub unlock_elite: u8,
    /// How many levels the data has: 7, or 10 with masteries.
    pub levels: usize,
}

#[derive(Serialize)]
pub struct ModuleInfo {
    pub name: String,
    /// The short label shown in game, e.g. `MAR-X`.
    pub type_name: String,
    pub unlock_elite: u8,
    pub unlock_level: u32,
    pub levels: usize,
}

pub fn detail(op: &OperatorData) -> OpDetail {
    OpDetail {
        id: op.id.clone(),
        name: op.name.clone(),
        rarity: op.rarity,
        class: op.class_name().into(),
        damage_type: op.damage_type,
        deals_damage: op.deals_damage,
        max_levels: op.phases.iter().map(|p| p.max_level).collect(),
        skills: op
            .skills
            .iter()
            .map(|s| SkillInfo { name: s.name.clone(), unlock_elite: s.unlock_elite, levels: s.levels.len() })
            .collect(),
        modules: op
            .modules
            .iter()
            .map(|m| ModuleInfo {
                name: m.name.clone(),
                type_name: m.type_name.clone(),
                unlock_elite: m.unlock_elite,
                unlock_level: m.unlock_level,
                levels: m.levels.len(),
            })
            .collect(),
    }
}

#[derive(Serialize)]
pub struct Report {
    pub stats: Stats,
    /// Plain normal attacks, without any skill.
    pub normal_dps: f64,
    /// One row per skill, in game order.
    pub skills: Vec<SkillRow>,
    /// What the squad list shows for this build.
    pub headline: Headline,
}

#[derive(Serialize)]
pub struct Stats {
    pub hp: f64,
    pub atk: f64,
    pub def: f64,
    pub res: f64,
    /// Seconds between normal attacks, after attack speed.
    pub interval: f64,
    pub aspd: f64,
}

#[derive(Serialize)]
pub struct SkillRow {
    pub name: String,
    /// `timed`, `ammo`, `next-attack`, `instant`, `passive`, `utility`,
    /// `locked` (needs a higher elite) or `error`.
    pub kind: &'static str,
    pub value: Option<f64>,
    /// What `value` means, e.g. "DPS while on"; for locked skills, what unlocks them.
    pub unit: String,
    /// Level, duration and SP, e.g. "M3 · 15 s · 30 SP · auto".
    pub detail: String,
    /// Some of the skill's effects aren't modeled, so the number is an estimate.
    pub approx: bool,
}

#[derive(Serialize)]
pub struct Headline {
    pub value: Option<f64>,
    /// e.g. "S3 DPS", "per S3 use", or "Healer" when there's no value.
    pub label: String,
    pub approx: bool,
}

pub fn compute(op: &OperatorData, c: &BuildChoice, enemy: &Enemy) -> Result<Report, String> {
    let stats = op.stats(c).map_err(|e| e.to_string())?;
    let setup = op.setup(c).map_err(|e| e.to_string())?;
    let normal_dps = setup.normal.dps(enemy);
    let skills: Vec<SkillRow> =
        op.skills.iter().enumerate().map(|(i, skill)| skill_row(op, c, enemy, i, &skill.name)).collect();
    let headline = headline(op, c, normal_dps, &skills);
    Ok(Report {
        stats: Stats {
            hp: stats.max_hp,
            atk: stats.atk,
            def: stats.def,
            res: stats.res,
            interval: setup.normal.attack_interval(),
            aspd: stats.attack_speed,
        },
        normal_dps,
        skills,
        headline,
    })
}

/// Highest skill level allowed at an elite: 4 at E0, 7 at E1, masteries at E2.
pub fn max_skill_level(elite: u8, levels: usize) -> u8 {
    let cap = match elite {
        0 => 4,
        1 => 7,
        _ => 10,
    };
    levels.min(cap) as u8
}

/// One skill's numbers. The chosen skill uses the chosen level; the others use
/// the same level where they can, so the rows compare like with like.
fn skill_row(op: &OperatorData, c: &BuildChoice, enemy: &Enemy, index: usize, name: &str) -> SkillRow {
    let skill = &op.skills[index];
    let mut row =
        SkillRow { name: name.into(), kind: "locked", value: None, unit: String::new(), detail: String::new(), approx: false };
    if c.elite < skill.unlock_elite {
        row.unit = format!("unlocks at E{}", skill.unlock_elite);
        return row;
    }
    let cap = max_skill_level(c.elite, skill.levels.len());
    let level = if c.skill == Some(index) { c.skill_level } else { c.skill_level.clamp(1, cap.max(1)) };
    let this = BuildChoice { skill: Some(index), skill_level: level, ..c.clone() };
    let (setup, l) = match (op.setup(&this), op.chosen_skill(&this)) {
        (Ok(setup), Ok(Some((_, l)))) => (setup, l),
        (Err(e), _) | (_, Err(e)) => {
            row.kind = "error";
            row.unit = e.to_string();
            return row;
        }
        (Ok(_), Ok(None)) => return row,
    };

    row.kind = kind_name(l.kind);
    row.detail = describe(l, level);
    row.approx = !l.unhandled.is_empty() || l.kind == SkillKind::Passive;
    if !op.deals_damage {
        row.unit = "heals or supports, not counted".into();
        row.approx = false;
        return row;
    }
    let (value, unit) = match l.kind {
        SkillKind::Timed | SkillKind::Ammo => (Some(setup.skill_dps(enemy)), "DPS while on"),
        SkillKind::Passive => (Some(setup.skill_dps(enemy)), "DPS with effect on"),
        SkillKind::Proc => (Some(setup.normal_dps(enemy)), "DPS, averaged"),
        SkillKind::Burst => (setup.burst_damage(enemy), "damage per use"),
        SkillKind::Utility => (None, "no damage change"),
    };
    row.value = value;
    row.unit = unit.into();
    row
}

fn headline(op: &OperatorData, c: &BuildChoice, normal_dps: f64, skills: &[SkillRow]) -> Headline {
    if !op.deals_damage {
        let label = if op.profession == "MEDIC" { "Healer" } else { "No damage" };
        return Headline { value: None, label: label.into(), approx: false };
    }
    if let Some((i, row)) = c.skill.and_then(|i| skills.get(i).map(|row| (i, row))) {
        if let Some(value) = row.value {
            let slot = format!("S{}", i + 1);
            let label = match row.kind {
                "instant" => format!("per {slot} use"),
                "next-attack" => format!("{slot} DPS, averaged"),
                _ => format!("{slot} DPS"),
            };
            return Headline { value: Some(value), label, approx: row.approx };
        }
    }
    Headline { value: Some(normal_dps), label: "normal DPS".into(), approx: false }
}

fn kind_name(kind: SkillKind) -> &'static str {
    match kind {
        SkillKind::Timed => "timed",
        SkillKind::Ammo => "ammo",
        SkillKind::Proc => "next-attack",
        SkillKind::Burst => "instant",
        SkillKind::Passive => "passive",
        SkillKind::Utility => "utility",
    }
}

/// e.g. "M3 · 15 s · 30 SP · auto".
fn describe(l: &SkillLevel, level: u8) -> String {
    let mut parts = vec![if level >= 8 { format!("M{}", level - 7) } else { format!("Lv{level}") }];
    match l.kind {
        SkillKind::Timed if l.duration > 0.0 => parts.push(format!("{} s", short(l.duration))),
        SkillKind::Ammo => {
            if let Some(ammo) = l.ammo {
                parts.push(format!("{} ammo", short(ammo)));
            }
        }
        SkillKind::Proc => parts.push("next attack".into()),
        SkillKind::Burst => parts.push("instant".into()),
        SkillKind::Passive => parts.push("passive".into()),
        _ => {}
    }
    if l.sp_cost > 0.0 {
        let sp = short(l.sp_cost);
        parts.push(match l.sp_recovery {
            SpRecovery::Attack => format!("{sp} SP from attacks"),
            SpRecovery::Hit => format!("{sp} SP from hits taken"),
            SpRecovery::Time | SpRecovery::None => format!("{sp} SP"),
        });
    }
    if l.auto_trigger {
        parts.push("auto".into());
    }
    parts.join(" · ")
}

/// 15.0 → "15", 1.25 → "1.3".
fn short(x: f64) -> String {
    format!("{}", (x * 10.0).round() / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_level_caps_follow_promotion() {
        assert_eq!(max_skill_level(0, 10), 4);
        assert_eq!(max_skill_level(1, 10), 7);
        assert_eq!(max_skill_level(2, 10), 10);
        assert_eq!(max_skill_level(2, 7), 7);
    }

    #[test]
    fn short_numbers() {
        assert_eq!(short(15.0), "15");
        assert_eq!(short(1.25), "1.3");
    }
}
