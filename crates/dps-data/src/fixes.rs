//! Skills described by hand where the game's parameters alone don't say how
//! they deal damage.
//!
//! [`crate::convert`] reads a skill's parameters by name, which is right for
//! about half of the skills. The rest deal extra hits, damage over time or a
//! blast at the end, or use a parameter in their own way. `fixes/*.json`
//! says how, by skill id, in terms of the same parameters, so a fix holds at
//! every skill level and through balance changes:
//!
//! ```json
//! {
//!   "skchr_example_3": {
//!     "set": { "atk_scale": "attack@atk_scale", "hits": 2 },
//!     "extras": [{ "scale": "blast_scale", "type": "arts", "when": "end", "targets": "max_target" }],
//!     "approx": "what is still left out, if anything"
//!   }
//! }
//! ```

use std::collections::BTreeMap;
use std::sync::OnceLock;

use dps_core::DamageType;
use serde::Deserialize;

use crate::model::{Effects, ExtraEffect, ExtraWhen, SkillKind, SkillLevel};
use crate::raw::Blackboard;

/// A number, or how to get it from the skill's parameters.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Number(f64),
    /// The parameter with exactly this name.
    Key(String),
    /// `key * mul + add`; also `times`, another parameter to multiply by.
    Sum {
        key: String,
        #[serde(default = "one")]
        mul: f64,
        #[serde(default)]
        add: f64,
        #[serde(default)]
        times: Option<String>,
    },
}

fn one() -> f64 {
    1.0
}

impl Value {
    pub(crate) fn get(&self, params: &[Blackboard]) -> Result<f64, String> {
        let param = |key: &str| {
            params.iter().find(|p| p.key == key).map(|p| p.value).ok_or_else(|| format!("fix: no parameter {key}"))
        };
        match self {
            Self::Number(n) => Ok(*n),
            Self::Key(key) => param(key),
            Self::Sum { key, mul, add, times } => {
                let by = times.as_deref().map_or(Ok(1.0), param)?;
                Ok(param(key)? * by * mul + add)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum When {
    Attack,
    Start,
    End,
    Every(Value),
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Extra {
    /// Damage of one hit as a part of the operator's ATK.
    scale: Value,
    #[serde(rename = "type")]
    damage_type: Option<DamageType>,
    when: When,
    hits: Option<Value>,
    /// The most enemies it hits; one if left out.
    targets: Option<Value>,
}

/// How a skill really works. Whatever is left out stays as the parameters
/// were read.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Fix {
    kind: Option<SkillKind>,
    #[serde(rename = "type")]
    damage_type: Option<DamageType>,
    /// Seconds, where the game's data doesn't say.
    duration: Option<Value>,
    /// Effects by their name in [`Effects`], replacing what was read.
    set: BTreeMap<String, Value>,
    /// The skill goes off by itself as the operator is placed.
    on_placing: bool,
    /// The operator doesn't attack while the skill is on: only `extras` count.
    no_attack: bool,
    /// The class trait isn't added. The numbers hold it already (the drone
    /// of a Mech-Accord Caster, a Spreadshooter's 150% on the row in
    /// front), or the damage isn't the operator's own attack.
    trait_in: bool,
    extras: Vec<Extra>,
    /// What still isn't counted right. Without it the skill counts as exact.
    approx: Option<String>,
}

impl Fix {
    pub fn apply(&self, level: &mut SkillLevel, params: &[Blackboard]) {
        let mut problems: Vec<String> = Vec::new();
        let mut get = |value: &Value| value.get(params).map_err(|e| problems.push(e)).ok();
        if let Some(kind) = self.kind {
            level.kind = kind;
        }
        if self.damage_type.is_some() {
            level.damage_type = self.damage_type;
        }
        if let Some(seconds) = self.duration.as_ref().and_then(&mut get) {
            level.duration = seconds;
        }
        for (name, value) in &self.set {
            let Some(v) = get(value) else { continue };
            set_effect(&mut level.effects, name, v);
        }
        level.on_placing = self.on_placing;
        level.no_attack = self.no_attack;
        level.trait_in = self.trait_in;
        level.extras = self
            .extras
            .iter()
            .filter_map(|extra| {
                Some(ExtraEffect {
                    scale: get(&extra.scale)?,
                    damage_type: extra.damage_type,
                    hits: extra.hits.as_ref().map_or(Some(1.0), &mut get)?,
                    max_targets: extra.targets.as_ref().map_or(Some(1.0), &mut get)?,
                    when: match &extra.when {
                        When::Attack => ExtraWhen::Attack,
                        When::Start => ExtraWhen::Start,
                        When::End => ExtraWhen::End,
                        When::Every(seconds) => ExtraWhen::Every(get(seconds)?),
                    },
                })
            })
            .collect();
        level.unhandled = self.approx.iter().cloned().chain(problems).collect();
    }
}

/// Sets an effect by its name; `false` if there's none by that name.
fn set_effect(e: &mut Effects, name: &str, v: f64) -> bool {
    match name {
        "atk_pct" => e.atk_pct = v,
        "atk_flat" => e.atk_flat = v,
        "atk_scale" => e.atk_scale = v,
        "aspd" => e.aspd = v,
        "interval_delta" => e.interval_delta = v,
        "hits" => e.hits = Some(v),
        "max_targets" => e.max_targets = Some(v),
        "def_ignore_pct" => e.def_ignore_pct = v,
        "def_ignore_flat" => e.def_ignore_flat = v,
        "res_ignore_pct" => e.res_ignore_pct = v,
        "res_ignore_flat" => e.res_ignore_flat = v,
        "crit_chance" => e.crit_chance = v,
        "crit_scale" => e.crit_scale = v,
        "damage_mult" => e.damage_mult = v,
        _ => return false,
    }
    true
}

fn parse(json: &str) -> Result<BTreeMap<String, Fix>, String> {
    let fixes: BTreeMap<String, Fix> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    for (id, fix) in &fixes {
        for name in fix.set.keys() {
            if !set_effect(&mut Effects::default(), name, 0.0) {
                return Err(format!("{id}: no effect called {name}"));
            }
        }
    }
    Ok(fixes)
}

const FILES: [&str; 1] = [include_str!("fixes/skills.json")];

/// The fix for a skill, if it needs one.
pub fn fix_for(skill: &str) -> Option<&'static Fix> {
    static FIXES: OnceLock<BTreeMap<String, Fix>> = OnceLock::new();
    FIXES.get_or_init(|| FILES.iter().flat_map(|file| parse(file).expect("the fixes are checked by a test")).collect()).get(skill)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SpRecovery;

    #[test]
    fn the_fixes_can_be_read() {
        for file in FILES {
            parse(file).unwrap();
        }
    }

    #[test]
    fn a_fix_with_a_made_up_effect_is_refused() {
        assert!(parse(r#"{ "s": { "set": { "atk": 1 } } }"#).is_err());
        assert!(parse(r#"{ "s": { "sett": {} } }"#).is_err());
    }

    #[test]
    fn a_fix_reads_its_numbers_from_the_level() {
        let json = r#"{ "s": {
            "set": { "atk_scale": "first", "hits": 3 },
            "extras": [
                { "scale": { "key": "blast", "mul": 2, "add": 0.5 }, "type": "arts", "when": "end", "targets": "max" },
                { "scale": { "key": "blast", "times": "max" }, "when": { "every": "gap" } }
            ],
            "approx": "burn" } }"#;
        let fix = &parse(json).unwrap()["s"];
        let board = |pairs: &[(&str, f64)]| -> Vec<Blackboard> {
            pairs.iter().map(|&(k, v)| serde_json::from_value(serde_json::json!({ "key": k, "value": v })).unwrap()).collect()
        };
        let level = || SkillLevel {
            kind: SkillKind::Timed,
            auto_trigger: false,
            sp_recovery: SpRecovery::Time,
            sp_cost: 10.0,
            init_sp: 0.0,
            duration: 5.0,
            ammo: None,
            damage_type: None,
            effects: Effects { atk_scale: 9.0, atk_pct: 0.4, ..Effects::default() },
            extras: Vec::new(),
            on_placing: false,
            no_attack: false,
            trait_in: false,
            unhandled: vec!["blast".into()],
        };
        let mut l = level();
        fix.apply(&mut l, &board(&[("first", 1.5), ("blast", 2.0), ("max", 4.0), ("gap", 0.5)]));
        assert_eq!((l.effects.atk_scale, l.effects.hits, l.effects.atk_pct), (1.5, Some(3.0), 0.4));
        assert_eq!(l.extras[0], ExtraEffect { scale: 4.5, damage_type: Some(DamageType::Arts), hits: 1.0, max_targets: 4.0, when: ExtraWhen::End });
        assert_eq!((l.extras[1].scale, l.extras[1].when), (8.0, ExtraWhen::Every(0.5)));
        assert_eq!(l.unhandled, ["burn"]);

        // A parameter that's gone makes the skill approximate, not wrong.
        let mut l = level();
        fix.apply(&mut l, &board(&[("first", 1.5), ("max", 4.0), ("gap", 0.5)]));
        assert!(l.extras.is_empty());
        assert!(l.unhandled.contains(&"fix: no parameter blast".to_string()));
    }
}
