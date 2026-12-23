//! Checks against the real game tables. Ignored by default because the tables
//! are a ~50 MB download. To run:
//!
//! ```text
//! cargo run -p akdata -- fetch --server en
//! cargo test -p dps-data -- --ignored
//! ```
//!
//! Set `AKDATA_DIR` to use tables somewhere other than `data/en`.

use std::path::PathBuf;

use dps_core::Enemy;
use dps_data::{convert, BuildChoice, GameData, SkillKind, Tables, TalentWhen};

fn real_data() -> GameData {
    let dir = std::env::var_os("AKDATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/en"));
    let tables = Tables::load(&dir).unwrap_or_else(|e| panic!("{e}; run `akdata fetch` first"));
    convert("en", &tables)
}

#[test]
#[ignore = "needs downloaded game data"]
fn every_operator_converts_and_builds() {
    let data = real_data();
    assert!(data.operators.len() > 300, "only {} operators", data.operators.len());
    for op in &data.operators {
        assert!(!op.phases.is_empty(), "{} has no phases", op.name);
        // With every situational talent on, too.
        let all_on = BuildChoice { talents_on: (0..op.talents.len()).collect(), ..BuildChoice::maxed(op) };
        for c in [BuildChoice::maxed(op), all_on] {
            let setup = op.setup(&c).unwrap_or_else(|e| panic!("{}: {e}", op.name));
            for dps in [setup.normal_dps(&Enemy::default()), setup.skill_dps(&Enemy::default())] {
                assert!(dps.is_finite() && dps >= 0.0, "{}: DPS {dps}", op.name);
            }
        }
    }
    for kind in [SkillKind::Timed, SkillKind::Ammo, SkillKind::Proc, SkillKind::Burst, SkillKind::Passive] {
        assert!(
            data.operators.iter().flat_map(|o| &o.skills).any(|s| s.levels.iter().any(|l| l.kind == kind)),
            "no {kind:?} skills found"
        );
    }
}

#[test]
#[ignore = "needs downloaded game data"]
fn exusiai_matches_known_numbers() {
    let data = real_data();
    let ex = data.search("Exusiai")[0];
    assert_eq!(ex.id, "char_103_angel");
    let c = BuildChoice::maxed(ex);
    assert_eq!(ex.stats(&BuildChoice { trust_pct: 0.0, ..c.clone() }).unwrap().atk, 540.0);
    assert_eq!(ex.stats(&c).unwrap().atk, 630.0);

    // Talents at E2, potential 1: Fast Cartridge ASPD +12, Angel's Blessings ATK +6%.
    let talents: Vec<_> = ex.unlocked_talents(&c).map(|(_, t)| t).collect();
    assert_eq!(talents.len(), 2);
    assert!(talents.iter().all(|t| t.when == TalentWhen::Always && t.unhandled.is_empty()));
    assert_eq!(talents[0].effects.aspd, 12.0);
    assert_eq!(talents[1].effects.atk_pct, 0.06);

    // S3 M3: 110% ATK, 5 shots, attack interval 1.0 - 0.22 s (the
    // parameter says 0.11, but the game takes it twice), sped up by ASPD 112.
    let (skill, level) = ex.chosen_skill(&c).unwrap().unwrap();
    assert_eq!(skill.name, "Overloading Mode");
    assert_eq!(level.kind, SkillKind::Timed);
    assert!(level.is_exact());
    let dps = ex.setup(&c).unwrap().skill_dps(&Enemy::default());
    let expected = 630.0 * 1.06 * 1.1 * 5.0 / (0.78 / 1.12);
    assert!((dps - expected).abs() < 1e-6, "S3 DPS {dps}, expected {expected}");

    // Without talents (E0 has none unlocked) the numbers are the plain stats.
    let e0 = BuildChoice { elite: 0, level: 1, skill: Some(0), skill_level: 1, ..c.clone() };
    assert_eq!(ex.unlocked_talents(&e0).count(), 0);
}

#[test]
#[ignore = "needs downloaded game data"]
fn talents_are_read_by_kind() {
    let data = real_data();
    let talent = |op: &str, name: &str| {
        let op = data.search(op)[0];
        let t = op.talents.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("{} has no {name}", op.name));
        t.upgrades.last().unwrap().clone()
    };

    // A critical hit: 20% chance to deal 160%.
    let kroos = talent("Kroos", "Targeting - Primary");
    assert_eq!((kroos.when, kroos.effects.crit_chance, kroos.effects.crit_scale), (TalentWhen::Always, 0.2, 1.6));
    // Buffs every Caster, Eyjafjalla included.
    assert_eq!(talent("Eyjafjalla", "Pyrobreath").when, TalentWhen::Always);
    assert_eq!(talent("Fiammetta", "Herald of Revelations").when, TalentWhen::OutsideSkill);
    assert_eq!(talent("Kafka", "Misdirection").when, TalentWhen::DuringSkill);
    let absinthe = talent("Absinthe", "Enforcer");
    assert_eq!((absinthe.when, absinthe.effects.damage_mult), (TalentWhen::Situational, 1.3));
    assert_eq!(talent("Raidian", "Do Your Best~").when, TalentWhen::OthersOnly);
    // A separate hit isn't counted as a multiplier, only flagged.
    let kirin = talent("Kirin R Yato", "Kirin Bolts");
    assert!(kirin.effects.is_none() && !kirin.unhandled.is_empty());
    // Flat ATK per stack: ATK +30, up to 10 stacks.
    assert_eq!(talent("Ulpianus", "Nourish the Blood").effects.atk_flat, 300.0);
    // DP, healing and dodge talents are left out.
    assert!(data.search("Fang")[0].talents.is_empty());
    assert!(data.search("Durin")[0].talents.is_empty());
}

#[test]
#[ignore = "needs downloaded game data"]
fn situational_talents_only_count_when_turned_on() {
    let data = real_data();
    let absinthe = data.search("Absinthe")[0];
    let index = absinthe.talents.iter().position(|t| t.name == "Enforcer").unwrap();
    let off = BuildChoice::maxed(absinthe);
    let on = BuildChoice { talents_on: vec![index], ..off.clone() };
    let (_, enforcer) = absinthe.unlocked_talents(&off).find(|(i, _)| *i == index).unwrap();
    assert!(enforcer.effects.damage_mult > 1.0);
    let enemy = Enemy::default();
    let (off, on) = (absinthe.setup(&off).unwrap(), absinthe.setup(&on).unwrap());
    assert!((on.normal_dps(&enemy) / off.normal_dps(&enemy) - enforcer.effects.damage_mult).abs() < 1e-9);
}

#[test]
#[ignore = "needs downloaded game data"]
fn healers_deal_no_damage() {
    let data = real_data();
    let lancet = data.search("Lancet-2")[0];
    assert!(!lancet.deals_damage);
}

#[test]
#[ignore = "needs downloaded game data"]
fn bosses_have_their_forms() {
    let data = real_data();
    let form = |boss: &str| -> Vec<(String, f64, f64)> {
        let found = data.find_enemies(boss);
        let boss = found.iter().find(|enemy| enemy.name == boss).unwrap_or_else(|| panic!("no {boss}"));
        boss.forms.iter().map(|form| (form.name.clone(), form.def, form.res)).collect()
    };
    let forms = |rows: [(&str, f64, f64); 2]| rows.map(|(name, def, res)| (name.to_owned(), def, res));
    assert_eq!(form("Patriot"), forms([("First form", 1500.0, 90.0), ("Second form", 500.0, 45.0)]));
    assert_eq!(form("Talulah"), forms([("Above half HP", 700.0, 50.0), ("Below half HP", 1400.0, 90.0)]));
    assert_eq!(form("'The Last Steam Knight'"), forms([("First form", 2000.0, 40.0), ("Second form", 500.0, 0.0)]));
    // Every boss the forms are written down for still has the talents they
    // name: a renamed one would leave it without forms.
    let table: serde_json::Value = serde_json::from_str(include_str!("../src/fixes/forms.json")).unwrap();
    for id in table.as_object().unwrap().keys() {
        let enemy = data.enemies.iter().find(|enemy| &enemy.id == id).unwrap_or_else(|| panic!("no {id}"));
        let found = data.find_enemies(&enemy.name);
        assert!(found.iter().filter(|other| &other.id == id).all(|other| other.forms.len() == 2), "{id} {}", enemy.name);
    }
}
