//! End-to-end import tests against small synthetic tables in `tests/fixtures`.
//! The fixtures copy the real tables' structure and quirks (`{}` for empty
//! lists, numeric `spType`, unordered module levels) with made-up operators.

use std::path::Path;

use dps_core::{DamageType, Enemy};
use dps_data::{
    convert, BuildChoice, BuildError, GameData, ModuleChoice, OperatorData, SkillKind, Tables, TalentWhen, FORMAT,
};

fn data() -> GameData {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    convert("en", &Tables::load(&dir).expect("fixtures load"))
}

fn op<'a>(data: &'a GameData, name: &str) -> &'a OperatorData {
    data.operators.iter().find(|o| o.name == name).unwrap_or_else(|| panic!("{name} missing"))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

const NO_ARMOR: Enemy = Enemy { def: 0.0, res: 0.0 };

#[test]
fn only_playable_operators_are_imported_sorted_by_name() {
    let names: Vec<_> = data().operators.iter().map(|o| o.name.clone()).collect();
    assert_eq!(names, ["Arty", "Boty", "Kira", "Testy"]);
}

#[test]
fn operator_fields_are_read() {
    let data = data();
    let t = op(&data, "Testy");
    assert_eq!(t.rarity, 6);
    assert_eq!(t.class_name(), "Sniper");
    assert_eq!(t.sub_profession, "fastshot");
    assert_eq!(t.damage_type, DamageType::Physical);
    assert!(t.deals_damage);
    assert_eq!(t.phases.len(), 3);
    assert_eq!(t.phases[2].max_level, 90);
    assert_eq!(t.phases[2].trust_bonus.atk, 90.0);
    assert_eq!(t.potentials.len(), 5);
    assert_eq!(t.potentials[2].atk, 27.0);
    assert_eq!(t.potentials[0].atk, 0.0); // DP cost only
    assert_eq!(t.skills.iter().map(|s| s.unlock_elite).collect::<Vec<_>>(), [0, 1, 2]);
    assert_eq!(t.skills[1].description, "Fires {times} shots, each dealing {atk_scale:0%} ATK as Physical damage and ignoring {def_penetrate_fixed} DEF");
}

#[test]
fn modules_skip_the_default_badge_and_sort_levels() {
    let data = data();
    let m = &op(&data, "Testy").modules;
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].type_name, "MAR-X");
    assert_eq!((m[0].unlock_elite, m[0].unlock_level), (2, 60));
    assert_eq!(m[0].levels.iter().map(|l| l.atk).collect::<Vec<_>>(), [27.0, 35.0, 41.0]);
    assert!(op(&data, "Arty").modules.is_empty());
}

#[test]
fn quirky_rows_parse() {
    let data = data();
    let arty = op(&data, "Arty");
    assert_eq!(arty.damage_type, DamageType::Arts);
    assert!(arty.potentials.is_empty()); // `{}`
    assert_eq!(arty.phases[0].trust_bonus, Default::default()); // `null`
    let kinds: Vec<_> = arty.skills.iter().map(|s| s.levels[0].kind).collect();
    assert_eq!(kinds, [SkillKind::Ammo, SkillKind::Passive, SkillKind::Utility]);
    assert_eq!(arty.skills[0].levels[0].ammo, Some(20.0));

    let boty = op(&data, "Boty");
    assert!(!boty.deals_damage);
    assert!(boty.skills.is_empty()); // `{}`
}

#[test]
fn maxed_build_uses_top_elite_and_last_skill() {
    let data = data();
    let t = op(&data, "Testy");
    let c = BuildChoice::maxed(t);
    assert_eq!((c.elite, c.level, c.skill, c.skill_level), (2, 90, Some(2), 2));
    assert_eq!(t.stats(&c).unwrap().atk, 630.0); // 540 + 90 trust
}

#[test]
fn timed_skill_profile() {
    let data = data();
    let t = op(&data, "Testy");
    let mut c = BuildChoice::maxed(t);
    let s = t.setup(&c).unwrap();
    // 630 * 1.1 per hit, 5 hits, interval (1 - 0.11) / 1.2 at +20 ASPD
    let expected = 630.0 * 1.1 * 5.0 / (0.89 / 1.2);
    assert!(close(s.skill_dps(&NO_ARMOR), expected));
    assert!(close(s.normal_dps(&NO_ARMOR), 630.0));
    assert!(s.proc_skill.is_none() && s.burst.is_none());

    // Multi-target skills hit up to `targets` enemies, capped by the skill.
    c.targets = 10.0;
    assert!(close(t.setup(&c).unwrap().skill_dps(&NO_ARMOR), expected * 3.0));
}

#[test]
fn proc_skill_is_averaged_into_normal_attacks() {
    let data = data();
    let t = op(&data, "Testy");
    let c = BuildChoice { elite: 0, level: 50, trust_pct: 100.0, skill: Some(0), skill_level: 2, ..Default::default() };
    let s = t.setup(&c).unwrap();
    let enemy = Enemy { def: 100.0, res: 0.0 };
    // ATK 390. Normal hit 290; every 5th attack (4 SP + 1) hits 780 - 100 = 680.
    assert!(close(s.proc_skill.as_ref().unwrap().every_attacks, 5.0));
    assert!(close(s.normal_dps(&enemy), (4.0 * 290.0 + 680.0) / 5.0));
    assert!(close(s.skill_dps(&enemy), 290.0));
}

#[test]
fn burst_skill_deals_one_volley() {
    let data = data();
    let t = op(&data, "Testy");
    let c = BuildChoice { elite: 1, level: 80, trust_pct: 100.0, skill: Some(1), skill_level: 1, ..Default::default() };
    let s = t.setup(&c).unwrap();
    // ATK 530, x2 = 1060 per shot; DEF 300 - 100 ignored = 200; 3 shots.
    let enemy = Enemy { def: 300.0, res: 0.0 };
    assert!(close(s.burst_damage(&enemy).unwrap(), 3.0 * 860.0));
}

#[test]
fn ammo_skill_applies_while_active() {
    let data = data();
    let arty = op(&data, "Arty");
    let c = BuildChoice { level: 50, skill: Some(0), ..Default::default() };
    let s = arty.setup(&c).unwrap();
    // ATK 400 * 1.5 = 600 arts, 20 RES -> 480 per hit, every 1.6 / 1.3 s.
    let enemy = Enemy { def: 0.0, res: 20.0 };
    assert!(close(s.skill_dps(&enemy), 480.0 * 1.3 / 1.6));
    assert_eq!(s.skill.damage_type, DamageType::Arts);
}

#[test]
fn utility_skill_and_healers_change_nothing() {
    let data = data();
    let arty = op(&data, "Arty");
    let c = BuildChoice { level: 50, skill: Some(2), ..Default::default() };
    let s = arty.setup(&c).unwrap();
    assert_eq!(s.skill, s.normal);

    let boty = op(&data, "Boty");
    let s = boty.setup(&BuildChoice::maxed(boty)).unwrap();
    assert_eq!(s.normal_dps(&NO_ARMOR), 0.0);
}

#[test]
fn potential_module_and_level_interpolation() {
    let data = data();
    let t = op(&data, "Testy");
    let c = BuildChoice {
        potential: 6,
        module: Some(ModuleChoice { index: 0, level: 3 }),
        ..BuildChoice::maxed(t)
    };
    let stats = t.stats(&c).unwrap();
    assert_eq!(stats.atk, 630.0 + 27.0 + 41.0);
    assert_eq!(stats.max_hp, 1600.0 + 190.0);

    let mid = BuildChoice { elite: 1, level: 40, ..Default::default() };
    assert!(close(t.stats(&mid).unwrap().atk, 300.0 + 140.0 * 39.0 / 79.0));
}

#[test]
fn invalid_builds_are_rejected() {
    let data = data();
    let t = op(&data, "Testy");
    let max = BuildChoice::maxed(t);
    let err = |c: BuildChoice| t.setup(&c).unwrap_err();

    assert_eq!(err(BuildChoice { elite: 3, ..max.clone() }), BuildError::EliteUnavailable { elite: 3, max: 2 });
    assert_eq!(err(BuildChoice { level: 91, ..max.clone() }), BuildError::LevelOutOfRange { level: 91, max: 90 });
    assert_eq!(err(BuildChoice { potential: 7, ..max.clone() }), BuildError::PotentialOutOfRange(7));
    assert_eq!(
        err(BuildChoice { elite: 1, level: 80, ..max.clone() }),
        BuildError::SkillLocked { index: 2, needs_elite: 2 }
    );
    assert_eq!(
        err(BuildChoice { skill_level: 3, ..max.clone() }),
        BuildError::SkillLevelOutOfRange { level: 3, max: 2 }
    );
    assert_eq!(err(BuildChoice { skill: Some(5), ..max.clone() }), BuildError::SkillUnavailable { index: 5, count: 3 });
    assert_eq!(
        err(BuildChoice { elite: 2, level: 59, module: Some(ModuleChoice { index: 0, level: 1 }), ..max.clone() }),
        BuildError::ModuleLocked { needs_elite: 2, needs_level: 60 }
    );
    assert_eq!(
        err(BuildChoice { module: Some(ModuleChoice { index: 0, level: 4 }), ..max.clone() }),
        BuildError::ModuleLevelOutOfRange { level: 4, max: 3 }
    );
}

#[test]
fn talents_unlock_and_apply_by_situation() {
    let data = data();
    let k = op(&data, "Kira");
    // The hidden talent and the DEF-only one are left out.
    let names: Vec<_> = k.talents.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Sharp Edge", "Skyward", "Battle Focus", "Cheer"]);
    assert_eq!(k.talents[0].upgrades.iter().map(|u| u.potential).collect::<Vec<_>>(), [1, 1, 5]);
    assert_eq!(k.talents[1].upgrades[0].description, "Increases ATK to 150% when attacking aerial targets");
    let when: Vec<_> = k.talents.iter().map(|t| t.upgrades[0].when).collect();
    assert_eq!(when, [TalentWhen::Always, TalentWhen::Situational, TalentWhen::DuringSkill, TalentWhen::OthersOnly]);

    // E0: only the first version of Sharp Edge. ATK 500 +8%, every 1.25 s.
    let e0 = BuildChoice { level: 50, ..Default::default() };
    assert!(close(k.setup(&e0).unwrap().normal_dps(&NO_ARMOR), 540.0 / 1.25));

    // E1 level 1: Sharp Edge becomes +10%; Battle Focus waits for level 30.
    // The skill hits 5 times for 100% ATK.
    let e1 = BuildChoice { elite: 1, level: 1, skill: Some(0), ..Default::default() };
    let s = k.setup(&e1).unwrap();
    assert!(close(s.normal_dps(&NO_ARMOR), 550.0 / 1.25));
    assert!(close(s.skill_dps(&NO_ARMOR), 550.0 * 5.0 / 1.25));

    // Level 70: Battle Focus adds ASPD +25, only while the skill is active.
    let e1 = BuildChoice { level: 70, ..e1 };
    let s = k.setup(&e1).unwrap();
    assert!(close(s.normal_dps(&NO_ARMOR), 550.0 / 1.25));
    assert!(close(s.skill_dps(&NO_ARMOR), 550.0 * 5.0 / (1.25 / 1.25)));

    // Skyward counts only when turned on. Cheer only buffs Snipers, so
    // turning it on changes nothing.
    let on = BuildChoice { talents_on: vec![1, 3], ..e1.clone() };
    assert!(close(k.setup(&on).unwrap().normal_dps(&NO_ARMOR), 550.0 * 1.5 / 1.25));

    // Potential 5 upgrades Sharp Edge to +12%.
    let p5 = BuildChoice { potential: 5, ..e1 };
    assert!(close(k.setup(&p5).unwrap().normal_dps(&NO_ARMOR), 560.0 / 1.25));
}

#[test]
fn search_by_id_name_and_part_of_name() {
    let data = data();
    assert_eq!(data.search("char_901_arty")[0].name, "Arty");
    assert_eq!(data.search("TESTY").len(), 1);
    assert_eq!(data.search("t").len(), 3);
    assert!(data.search("nobody").is_empty());
}

#[test]
fn bundle_round_trips_through_json() {
    let data = data();
    assert_eq!(data.format, FORMAT);
    let json = serde_json::to_string(&data).unwrap();
    let back: GameData = serde_json::from_str(&json).unwrap();
    assert_eq!(back, data);

    // Bundles from before formats were numbered still load, as format 0.
    let old = r#"{"server":"en","operators":[]}"#;
    assert_eq!(serde_json::from_str::<GameData>(old).unwrap().format, 0);
}
