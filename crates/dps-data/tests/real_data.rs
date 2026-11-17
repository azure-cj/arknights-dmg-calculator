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
use dps_data::{convert, BuildChoice, GameData, SkillKind, Tables};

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
        let setup = op.setup(&BuildChoice::maxed(op)).unwrap_or_else(|e| panic!("{}: {e}", op.name));
        let dps = setup.normal_dps(&Enemy::default());
        assert!(dps.is_finite() && dps >= 0.0, "{}: DPS {dps}", op.name);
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

    // S3 M3: 110% ATK, 5 shots, attack interval 1.0 - 0.11 s.
    let (skill, level) = ex.chosen_skill(&c).unwrap().unwrap();
    assert_eq!(skill.name, "Overloading Mode");
    assert_eq!(level.kind, SkillKind::Timed);
    assert!(level.is_exact());
    let dps = ex.setup(&c).unwrap().skill_dps(&Enemy::default());
    assert!((dps - 630.0 * 1.1 * 5.0 / 0.89).abs() < 1e-6, "S3 DPS {dps}");
}

#[test]
#[ignore = "needs downloaded game data"]
fn healers_deal_no_damage() {
    let data = real_data();
    let lancet = data.search("Lancet-2")[0];
    assert!(!lancet.deals_damage);
}
