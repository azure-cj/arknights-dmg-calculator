//! Bosses that don't have the same DEF and RES through the whole fight.
//!
//! What a boss does to itself is among its talents' parameters, next to
//! everything else it does, and nothing there says which of them are a form.
//! `fixes/forms.json` does: a boss's forms in the order they come, each with
//! the talent (`by`) that sets it apart from the boss's usual stats. The
//! numbers themselves come from the game's data, so they hold for each
//! version of the boss.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::stages::EnemyStats;

/// What an enemy's DEF and RES are during a part of the fight.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EnemyForm {
    /// What the player knows it by: `Second form`, `Below half HP`.
    pub name: String,
    pub def: f64,
    pub res: f64,
}

/// An enemy's talent parameters, by name.
pub(crate) type Talents = BTreeMap<String, f64>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Form {
    name: String,
    /// The talent whose `def` and `magic_resistance` are added. Without one
    /// it's the enemy's usual stats.
    by: Option<String>,
    /// The talent changes both, but only this one in this form.
    only: Option<Stat>,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stat {
    Def,
    Res,
}

impl Form {
    fn key(&self, stat: Stat) -> Option<String> {
        let by = self.by.as_ref().filter(|_| self.only.is_none_or(|only| only == stat))?;
        Some(format!("{by}.{}", if stat == Stat::Def { "def" } else { "magic_resistance" }))
    }
}

fn table() -> &'static HashMap<String, Vec<Form>> {
    static TABLE: OnceLock<HashMap<String, Vec<Form>>> = OnceLock::new();
    TABLE.get_or_init(|| serde_json::from_str(include_str!("fixes/forms.json")).expect("forms.json is valid"))
}

/// Whether one of the forms of the enemy `id` needs the parameter `key`.
pub(crate) fn needs(id: &str, key: &str) -> bool {
    let forms = table().get(id).map(Vec::as_slice).unwrap_or_default();
    forms.iter().any(|form| [Stat::Def, Stat::Res].into_iter().any(|stat| form.key(stat).as_deref() == Some(key)))
}

/// The forms of the enemy `id`, which has `stats` usually. None if it has the
/// same DEF and RES in all of them.
pub(crate) fn forms(id: &str, stats: EnemyStats, talents: &Talents) -> Vec<EnemyForm> {
    let forms = table().get(id).map(Vec::as_slice).unwrap_or_default();
    let forms: Vec<EnemyForm> = forms
        .iter()
        .map(|form| {
            let by = |stat| form.key(stat).and_then(|key| talents.get(&key).copied()).unwrap_or(0.0);
            EnemyForm {
                name: form.name.clone(),
                def: change(stats.def, by(Stat::Def), f64::INFINITY),
                res: change(stats.res, by(Stat::Res), 100.0),
            }
        })
        .collect();
    if forms.iter().all(|form| (form.def, form.res) == (forms[0].def, forms[0].res)) {
        return Vec::new();
    }
    forms
}

/// The game writes both `+200%` and `+3000` as a plain number, 2 or 3000. No
/// boss gains more than a few times its DEF, or as little as 5 points.
fn change(stat: f64, by: f64, most: f64) -> f64 {
    let new = if by.abs() <= 5.0 { stat * (1.0 + by) } else { stat + by };
    (new.clamp(0.0, most) * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(id: &str, def: f64, res: f64, talents: &[(&str, f64)]) -> Vec<(String, f64, f64)> {
        let talents = talents.iter().map(|&(key, value)| (key.to_owned(), value)).collect();
        let found = forms(id, EnemyStats { hp: 1.0, def, res }, &talents);
        found.into_iter().map(|form| (form.name, form.def, form.res)).collect()
    }

    #[test]
    fn a_form_can_add_a_share_or_points() {
        assert_eq!(
            numbers("enemy_1506_patrt", 500.0, 45.0, &[("shield.def", 2.0), ("shield.magic_resistance", 1.0)]),
            [("First form".to_owned(), 1500.0, 90.0), ("Second form".to_owned(), 500.0, 45.0)]
        );
        // One of each, and never below 0 or above 100.
        assert_eq!(
            numbers("enemy_1533_stmkgt", 1000.0, 30.0, &[("reborn.def", -1500.0), ("reborn.magic_resistance", 90.0)])[1],
            ("Second form".to_owned(), 0.0, 100.0)
        );
    }

    #[test]
    fn a_talent_can_be_split_between_forms() {
        let found = numbers("enemy_1516_jakill", 400.0, 20.0, &[("enhance.def", 1000.0), ("enhance.magic_resistance", 50.0)]);
        assert_eq!(found, [("Jailer form".to_owned(), 400.0, 70.0), ("Killer form".to_owned(), 1400.0, 20.0)]);
    }

    #[test]
    fn forms_that_are_all_the_same_are_none() {
        assert!(numbers("enemy_1506_patrt", 500.0, 45.0, &[]).is_empty());
        assert!(numbers("enemy_1002_nsabr", 500.0, 45.0, &[]).is_empty());
    }

    #[test]
    fn only_the_parameters_of_forms_are_needed() {
        assert!(needs("enemy_1506_patrt", "shield.def"));
        assert!(!needs("enemy_1506_patrt", "strength.def"));
        assert!(!needs("enemy_1002_nsabr", "shield.def"));
    }
}
