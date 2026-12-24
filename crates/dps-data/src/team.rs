//! What an operator's class does for its own damage, and what operators do
//! for each other's.
//!
//! The game's parameters don't say whom a talent or a skill is for, so
//! `fixes/team.json` lists the ones that change teammates' damage, each in
//! terms of the same parameters:
//!
//! ```json
//! [
//!   { "op": "char_example", "talent": 1, "group": "CASTER", "set": { "atk_pct": "atk" } },
//!   { "op": "char_example", "skill": 3, "enemy": true, "set": { "res_flat": { "key": "magic_resistance", "mul": -1 } } }
//! ]
//! ```
//!
//! A talent's counts while the operator is on the field and a skill's while
//! the skill is on, unless `when` says otherwise. It reaches everyone on the
//! field, or those in `group`, or, with `enemy`, the enemy everyone hits.
//! Whether an ally or the enemy is close enough isn't known: it's taken to be.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use dps_core::{AuraWhen, DamageType, Reach, TeamEffect};
use serde::Deserialize;

use crate::convert::Tables;
use crate::fixes::Value;
use crate::model::{Effects, ExtraEffect, ExtraWhen, TalentWhen, TeamBoost, TeamData, TeamVersion, TraitData};
use crate::raw;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct TeamFix {
    /// The operator's id.
    op: String,
    /// The talent, counted from 1 as in the game; or
    #[serde(default)]
    talent: Option<usize>,
    /// the skill, counted from 1.
    #[serde(default)]
    skill: Option<usize>,
    #[serde(default)]
    when: Option<AuraWhen>,
    /// The allies it's for, by the game's id for a class, branch or faction.
    #[serde(default)]
    group: Option<String>,
    /// It weakens the enemy, for everyone.
    #[serde(default)]
    enemy: bool,
    /// The operator gets it too: its own numbers don't hold it.
    #[serde(default)]
    own: bool,
    /// It counts only while the talent is switched on in the build: one
    /// that depends on the fight, like "blocked enemies".
    #[serde(default)]
    switch: bool,
    /// Effects by their name in [`TeamEffect`], and `inspire_of_atk`.
    set: BTreeMap<String, Value>,
    #[serde(default)]
    boost: Option<BoostFix>,
}

/// A skill, counted from 1, that makes a talent's effect `by` times as
/// strong while it's on. Both then count, so it's only for effects of which
/// the strongest counts. The skill is taken to bring about what the talent
/// depends on: it counts with the talent's switch off as well.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct BoostFix {
    skill: usize,
    by: Value,
}

/// Sets an effect by its name; `false` if there's none by that name.
fn set_effect(v: &mut TeamVersion, name: &str, value: f64) -> bool {
    let e = &mut v.effect;
    match name {
        "atk_pct" => e.atk_pct = value,
        "inspire_of_atk" => v.inspire_of_atk = value,
        "aspd" => e.aspd = value,
        "fragile" => e.fragile = value,
        "physical_taken" => e.physical_taken = value,
        "arts_taken" => e.arts_taken = value,
        "def_pct" => e.def_pct = value,
        "def_flat" => e.def_flat = value,
        "res_pct" => e.res_pct = value,
        "res_flat" => e.res_flat = value,
        _ => return false,
    }
    true
}

fn parse(json: &str) -> Result<Vec<TeamFix>, String> {
    let fixes: Vec<TeamFix> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    for fix in &fixes {
        let source = || format!("{} talent {:?} skill {:?}", fix.op, fix.talent, fix.skill);
        if fix.talent.is_some() == fix.skill.is_some() || fix.talent == Some(0) || fix.skill == Some(0) {
            return Err(format!("{}: one talent or one skill, counted from 1", source()));
        }
        if fix.set.is_empty() {
            return Err(format!("{}: nothing set", source()));
        }
        if fix.enemy && fix.group.is_some() {
            return Err(format!("{}: for a group or on the enemy, not both", source()));
        }
        if fix.switch && fix.talent.is_none() {
            return Err(format!("{}: only a talent has a switch", source()));
        }
        if let Some(boost) = &fix.boost {
            let strongest_counts = ["fragile", "physical_taken", "arts_taken", "inspire_of_atk"];
            if boost.skill == 0 || fix.talent.is_none() || fix.set.keys().any(|name| !strongest_counts.contains(&name.as_str())) {
                return Err(format!("{}: a boost is by a skill counted from 1, for a talent's effects that don't add up", source()));
            }
        }
        let blank = &mut TeamVersion { unlock_elite: 0, unlock_level: 0, potential: 0, effect: TeamEffect::default(), inspire_of_atk: 0.0 };
        if let Some(name) = fix.set.keys().find(|name| !set_effect(blank, name, 0.0)) {
            return Err(format!("{}: no effect called {name}", source()));
        }
    }
    Ok(fixes)
}

fn fixes() -> &'static [TeamFix] {
    static FIXES: OnceLock<Vec<TeamFix>> = OnceLock::new();
    FIXES.get_or_init(|| parse(include_str!("fixes/team.json")).expect("the team list is checked by a test"))
}

/// How many operators' talents and skills the list holds, for checking that
/// the game's tables still have them all.
pub fn listed() -> usize {
    fixes().len()
}

/// What the operator does for its teammates, from the list.
pub(crate) fn team_of(id: &str, c: &raw::Character, tables: &Tables) -> Vec<TeamData> {
    fixes().iter().filter(|fix| fix.op == id).filter_map(|fix| team_data(fix, c, tables)).collect()
}

fn team_data(fix: &TeamFix, c: &raw::Character, tables: &Tables) -> Option<TeamData> {
    let version = |unlock: (u8, u32, u8), board: &[raw::Blackboard]| {
        let mut v = TeamVersion { unlock_elite: unlock.0, unlock_level: unlock.1, potential: unlock.2, effect: TeamEffect::default(), inspire_of_atk: 0.0 };
        for (name, value) in &fix.set {
            set_effect(&mut v, name, value.get(board).ok()?);
        }
        Some(v)
    };
    let levels = |skill: usize| Some(&tables.skills.get(c.skills.get(skill)?.skill_id.as_ref()?)?.levels);
    let (name, skill, versions) = match (fix.talent, fix.skill) {
        (Some(n), _) => {
            let shown: Vec<_> = c.talents.get(n - 1)?.candidates.iter().filter(|c| !c.is_hide_talent).collect();
            let name = shown.iter().rev().find_map(|c| c.name.clone())?;
            // A version from before the talent did this is left out.
            let versions: Vec<TeamVersion> = (shown.iter())
                .filter_map(|c| {
                    let unlock = (crate::convert::parse_phase(&c.unlock_condition.phase), c.unlock_condition.level, c.required_potential_rank.saturating_add(1).min(6));
                    version(unlock, &c.blackboard)
                })
                .collect();
            (name, None, versions)
        }
        (None, Some(n)) => {
            let levels = levels(n - 1)?;
            let versions: Option<Vec<TeamVersion>> = levels.iter().map(|l| version((0, 0, 0), &l.blackboard)).collect();
            (levels.last()?.name.clone(), Some(n - 1), versions?)
        }
        (None, None) => return None,
    };
    if versions.is_empty() {
        return None;
    }
    let boost = match &fix.boost {
        Some(b) => {
            let by: Option<Vec<f64>> = levels(b.skill - 1)?.iter().map(|l| b.by.get(&l.blackboard).ok()).collect();
            Some(TeamBoost { skill: b.skill - 1, by: by? })
        }
        None => None,
    };
    let reach = match (&fix.group, fix.enemy) {
        (Some(group), _) => Reach::Group(group.clone()),
        (None, true) => Reach::Enemy,
        (None, false) => Reach::Allies,
    };
    let when = fix.when.unwrap_or(if skill.is_some() { AuraWhen::Skill } else { AuraWhen::Field });
    Some(TeamData { name, skill, when, reach, own: fix.own, switch: fix.switch, versions, boost })
}

/// The groups an operator is in, by the game's ids.
pub(crate) fn groups_of(c: &raw::Character) -> Vec<String> {
    let rarity = match c.rarity.strip_prefix("TIER_") {
        Some(_) => c.rarity.clone(),
        // Older tables count stars from 0.
        None => format!("TIER_{}", crate::convert::parse_rarity(&c.rarity)),
    };
    let named = [Some(&c.profession), c.sub_profession_id.as_ref(), c.position.as_ref(), Some(&rarity), c.nation_id.as_ref(), c.group_id.as_ref(), c.team_id.as_ref()];
    let mut groups: Vec<String> = Vec::new();
    for group in named.into_iter().flatten().filter(|g| !g.is_empty()) {
        if !groups.contains(group) {
            groups.push(group.clone());
        }
    }
    groups
}

/// What the operator's class does for its damage, where that's counted.
/// Its numbers are the game's.
pub(crate) fn class_trait(c: &raw::Character) -> Option<TraitData> {
    let number = |key: &str| {
        let boards = c.class_trait.iter().flat_map(|t| t.candidates.iter()).flat_map(|v| v.blackboard.iter());
        boards.filter(|b| b.key == key).map(|b| b.value).reduce(f64::max).filter(|v| *v > 0.0)
    };
    let scaled = |key: &str| number(key).map(|atk_scale| Effects { atk_scale, ..Effects::default() });
    let (effects, extras, when, asks) = match c.sub_profession_id.as_deref()? {
        // Hunters: more ATK while there's ammo, which there is.
        "hunter" => (scaled("atk_scale")?, Vec::new(), TalentWhen::Always, ""),
        // Mech-Accord Casters: the drone hits along with every attack, at
        // its most once it has stayed on one enemy.
        "funnel" => {
            let drone = ExtraEffect { scale: number("max_atk_scale")?, damage_type: Some(DamageType::Arts), hits: 1.0, max_targets: 1.0, when: ExtraWhen::Attack };
            (Effects::default(), vec![drone], TalentWhen::Always, "")
        }
        "instructor" => (scaled("atk_scale")?, Vec::new(), TalentWhen::Situational, "The enemy isn't blocked by this operator"),
        "tactician" => (scaled("atk_scale")?, Vec::new(), TalentWhen::Situational, "The enemy is blocked by this operator's Reinforcements"),
        "reaperrange" => (scaled("atk_scale")?, Vec::new(), TalentWhen::Situational, "The enemy is in the row straight ahead"),
        _ => return None,
    };
    let description = crate::convert::strip_tags(c.description.as_deref().unwrap_or("")).trim().to_owned();
    Some(TraitData { description, effects, extras, when, asks: asks.to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_team_list_can_be_read() {
        let fixes = parse(include_str!("fixes/team.json")).unwrap();
        assert!(fixes.len() >= 30);
        // Nothing is listed twice.
        for (i, a) in fixes.iter().enumerate() {
            assert!(!fixes[..i].iter().any(|b| (&a.op, a.talent, a.skill, &a.group, a.enemy) == (&b.op, b.talent, b.skill, &b.group, b.enemy)), "{} is listed twice", a.op);
        }
    }

    #[test]
    fn a_list_that_makes_no_sense_is_refused() {
        let ok = r#"[{ "op": "a", "talent": 1, "set": { "atk_pct": "atk" } }]"#;
        assert!(parse(ok).is_ok());
        assert!(parse(r#"[{ "op": "a", "talent": 1, "switch": true, "set": { "fragile": "f" }, "boost": { "skill": 3, "by": "x" } }]"#).is_ok());
        for bad in [
            r#"[{ "op": "a", "set": { "atk_pct": "atk" } }]"#,
            r#"[{ "op": "a", "talent": 1, "skill": 1, "set": { "atk_pct": "atk" } }]"#,
            r#"[{ "op": "a", "talent": 0, "set": { "atk_pct": "atk" } }]"#,
            r#"[{ "op": "a", "talent": 1, "set": {} }]"#,
            r#"[{ "op": "a", "talent": 1, "set": { "atk": "atk" } }]"#,
            r#"[{ "op": "a", "talent": 1, "group": "CASTER", "enemy": true, "set": { "atk_pct": "atk" } }]"#,
            r#"[{ "op": "a", "talent": 1, "sett": { "atk_pct": "atk" } }]"#,
            r#"[{ "op": "a", "skill": 1, "switch": true, "set": { "atk_pct": "atk" } }]"#,
            r#"[{ "op": "a", "talent": 1, "set": { "fragile": "f" }, "boost": { "skill": 0, "by": "x" } }]"#,
            r#"[{ "op": "a", "talent": 1, "set": { "atk_pct": "atk" }, "boost": { "skill": 1, "by": "x" } }]"#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
