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

use dps_core::{AuraWhen, Enemy, HitWhen, Reach};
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
fn class_traits_are_counted() {
    let data = real_data();
    let one = |name: &str| data.search(name)[0];
    let enemy = Enemy::default();

    // Hunters hit for 120% ATK with ammo, always.
    let ray = one("Ray");
    let t = ray.class_trait.as_ref().unwrap();
    assert_eq!((t.when, t.effects.atk_scale), (TalentWhen::Always, 1.2));
    let setup = ray.setup(&BuildChoice::maxed(ray)).unwrap();
    assert!((setup.normal.atk_scale - 1.2).abs() < 1e-9);
    assert!(setup.skill.atk_scale >= 1.2);

    // Instructors only on enemies they don't block: the player says so.
    let dobermann = one("Dobermann");
    let t = dobermann.class_trait.as_ref().unwrap();
    assert_eq!((t.when, t.effects.atk_scale), (TalentWhen::Situational, 1.2));
    let off = BuildChoice::maxed(dobermann);
    let on = BuildChoice { talents_on: vec![dobermann.trait_switch()], ..off.clone() };
    let (off, on) = (dobermann.setup(&off).unwrap(), dobermann.setup(&on).unwrap());
    assert!((on.skill_dps(&enemy) / off.skill_dps(&enemy) - 1.2).abs() < 1e-9);
    assert_eq!(one("Closure").class_trait.as_ref().unwrap().effects.atk_scale, 1.5);
    assert_eq!(one("Pinecone").class_trait.as_ref().unwrap().effects.atk_scale, 1.5);

    // A Mech-Accord Caster's drone hits along with her, for 110% ATK.
    let kjera = one("Kjera");
    let first = BuildChoice { skill: Some(0), skill_level: 7, ..BuildChoice::maxed(kjera) };
    let setup = kjera.setup(&first).unwrap();
    assert_eq!(setup.extras.len(), 1);
    assert_eq!((setup.extras[0].profile.atk_scale, setup.extras[0].when), (1.1, HitWhen::Attack));
    assert!((setup.skill_dps(&enemy) / setup.skill.dps(&enemy) - 2.1).abs() < 1e-9);
    assert!(!kjera.skills[0].levels[6].unhandled.is_empty());
    // Not twice where the skill's own numbers hold it.
    let second = kjera.setup(&BuildChoice::maxed(kjera)).unwrap();
    assert_eq!(second.extras.len(), 1);
    assert!(kjera.skills[1].levels[9].trait_in);
    let executor = one("Executor");
    let with = BuildChoice { skill: Some(0), skill_level: 7, talents_on: vec![executor.trait_switch()], ..BuildChoice::maxed(executor) };
    let without = BuildChoice { talents_on: Vec::new(), ..with.clone() };
    assert_eq!(executor.setup(&with).unwrap().skill.atk_scale, executor.setup(&without).unwrap().skill.atk_scale);

    // Classes without one that's counted have none.
    assert!(one("Exusiai").class_trait.is_none());
}

#[test]
#[ignore = "needs downloaded game data"]
fn what_operators_do_for_their_team_is_read() {
    let data = real_data();
    let one = |name: &str| data.search(name)[0];
    // Everything on the list is found in the tables, with numbers that make sense.
    let found: usize = data.operators.iter().map(|op| op.team.len()).sum();
    assert_eq!(found, dps_data::team_listed());
    for op in &data.operators {
        for team in &op.team {
            assert!(!team.name.is_empty() && !team.versions.is_empty(), "{}", op.name);
            if let Some(skill) = team.skill {
                assert_eq!(team.versions.len(), op.skills[skill].levels.len(), "{} {}", op.name, team.name);
            }
            for v in &team.versions {
                let e = v.effect;
                let parts = [e.atk_pct, v.inspire_of_atk, e.fragile, e.physical_taken, e.arts_taken, e.def_pct, e.res_pct];
                assert!(parts.iter().all(|p| (0.0..=1.5).contains(p)), "{} {}: {v:?}", op.name, team.name);
                assert!((0.0..=60.0).contains(&e.aspd) && (0.0..=500.0).contains(&e.def_flat) && (0.0..=50.0).contains(&e.res_flat), "{} {}: {v:?}", op.name, team.name);
                assert!(parts.iter().sum::<f64>() + e.aspd + e.def_flat + e.res_flat > 0.0, "{} {}: nothing", op.name, team.name);
            }
            if let Some(boost) = &team.boost {
                assert_eq!(boost.by.len(), op.skills[boost.skill].levels.len(), "{} {}", op.name, team.name);
                assert!(boost.by.iter().all(|by| (1.0..=3.0).contains(by)), "{} {}", op.name, team.name);
            }
            // A group is one that some operator is in.
            if let Reach::Group(group) = &team.reach {
                assert!(group == "ammo" || data.operators.iter().any(|o| o.groups.contains(group)), "{}: nobody is in {group}", op.name);
            }
        }
    }

    // Eyjafjalla on the field: Casters' ATK +14% at Elite 2, +16% with potential 5.
    let eyja = one("Eyjafjalla");
    let aura = &eyja.setup(&BuildChoice::maxed(eyja)).unwrap().auras[0];
    assert_eq!((aura.when, &aura.reach, aura.own), (AuraWhen::Field, &Reach::Group("CASTER".into()), false));
    assert!((aura.effect.atk_pct - 0.14).abs() < 1e-9);
    let potential = BuildChoice { potential: 6, ..BuildChoice::maxed(eyja) };
    assert!((eyja.setup(&potential).unwrap().auras[0].effect.atk_pct - 0.16).abs() < 1e-9);
    assert!(one("Amiya").groups.contains(&"CASTER".to_string()));
    // Before the talent unlocks there's nothing.
    let fresh = BuildChoice { elite: 0, level: 1, skill: Some(0), skill_level: 1, ..BuildChoice::default() };
    assert!(eyja.setup(&fresh).unwrap().auras.is_empty());

    // Ifrit: enemies in range lose 40% RES, and 20 more during her third skill.
    let ifrit = one("Ifrit");
    let auras = ifrit.setup(&BuildChoice::maxed(ifrit)).unwrap().auras;
    assert_eq!(auras.len(), 2);
    assert!(auras.iter().all(|a| a.reach == Reach::Enemy));
    assert!((auras[0].effect.res_pct - 0.4).abs() < 1e-9 && auras[0].when == AuraWhen::Field);
    assert!((auras[1].effect.res_flat - 20.0).abs() < 1e-9 && auras[1].when == AuraWhen::Skill);
    // With another skill picked, only the talent.
    let other = BuildChoice { skill: Some(1), ..BuildChoice::maxed(ifrit) };
    assert_eq!(ifrit.setup(&other).unwrap().auras.len(), 1);

    // Sora's second skill: Inspiration of all her ATK.
    let sora = one("Sora");
    let c = BuildChoice::maxed(sora);
    let aura = &sora.setup(&c).unwrap().auras[0];
    assert!((aura.effect.inspire - sora.stats(&c).unwrap().atk).abs() < 1e-6);
    assert_eq!((aura.when, &aura.reach), (AuraWhen::Skill, &Reach::Allies));

    // Suzuran: Slowed enemies take 20% more damage, which the player says
    // they are; during her third skill twice that, and it slows them itself.
    let suzuran = one("Suzuran");
    let fragile = |c: &BuildChoice| -> Vec<(AuraWhen, f64)> {
        let auras = suzuran.setup(c).unwrap().auras;
        auras.iter().map(|a| (a.when, (a.effect.fragile * 100.0).round())).collect()
    };
    let switch = suzuran.talents.iter().position(|t| t.name == "Binding Circle").unwrap();
    let (off, on) = (BuildChoice::maxed(suzuran), BuildChoice { talents_on: vec![switch], ..BuildChoice::maxed(suzuran) });
    assert_eq!(fragile(&off), [(AuraWhen::Skill, 40.0)]);
    assert_eq!(fragile(&on), [(AuraWhen::Skill, 40.0), (AuraWhen::Field, 20.0)]);
    assert!(fragile(&BuildChoice { skill: Some(0), skill_level: 7, ..off }).is_empty());

    // What's in an operator's own numbers isn't marked as for itself too,
    // and what isn't, is: Pallas is a Minoan with nothing of her talent counted.
    let pallas = one("Pallas");
    let aura = &pallas.setup(&BuildChoice::maxed(pallas)).unwrap().auras[0];
    assert!(aura.own && (aura.effect.atk_pct - 0.25).abs() < 1e-9 && pallas.groups.contains(&"minos".to_string()));
    for op in &data.operators {
        for team in op.team.iter().filter(|team| team.switch) {
            let talent = op.talents.iter().find(|t| t.name == team.name).unwrap_or_else(|| panic!("{}: no switch for {}", op.name, team.name));
            assert!(talent.upgrades.iter().all(|u| u.when == dps_data::TalentWhen::Situational), "{} {}", op.name, team.name);
        }
    }

    // Ammo skills are a group of their own, for Exusiai the New Covenant.
    let chen = one("Ch'en the Holungday");
    assert!(chen.setup(&BuildChoice::maxed(chen)).unwrap().groups.contains(&"ammo".to_string()));
    assert!(!eyja.setup(&BuildChoice::maxed(eyja)).unwrap().groups.contains(&"ammo".to_string()));
}

#[test]
#[ignore = "needs downloaded game data"]
fn teammates_change_each_others_numbers_in_a_battle() {
    use dps_core::{Battle, BattleEvent};
    let data = real_data();
    let setup = |name: &str| {
        let op = data.search(name)[0];
        op.setup(&BuildChoice::maxed(op)).unwrap()
    };
    let (eyja, ifrit) = (setup("Eyjafjalla"), setup("Ifrit"));
    let enemy = Enemy { def: 300.0, res: 50.0 };
    let mut battle = Battle::new(enemy, vec![eyja.clone(), ifrit.clone()]);
    let event = |battle: &mut Battle, event: BattleEvent| battle.apply(event).unwrap();
    let dps = |battle: &Battle, id: &str| battle.snapshot().operators.iter().find(|o| o.id == id).unwrap().live_dps;
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6 * b.abs().max(1.0);

    event(&mut battle, BattleEvent::Deployed { op: eyja.id.clone() });
    event(&mut battle, BattleEvent::SkillStarted { op: eyja.id.clone() });
    assert!(near(dps(&battle, &eyja.id), eyja.skill_dps(&enemy)));
    // Her own talent is for the other Casters, of which there are none yet:
    // it isn't given to her twice, and isn't named.
    assert!(battle.snapshot().auras.is_empty());

    // Ifrit on the field takes 40% off the enemy's RES for Eyjafjalla.
    event(&mut battle, BattleEvent::Deployed { op: ifrit.id.clone() });
    assert!(near(dps(&battle, &eyja.id), eyja.skill_dps(&Enemy { def: 300.0, res: 30.0 })));
    assert_eq!(battle.snapshot().auras.len(), 2);

    // Her third skill takes 20 more off first; and she has Eyjafjalla's +14% ATK for Casters.
    event(&mut battle, BattleEvent::SkillStarted { op: ifrit.id.clone() });
    assert!(near(dps(&battle, &eyja.id), eyja.skill_dps(&Enemy { def: 300.0, res: 18.0 })));
    assert_eq!(battle.snapshot().auras.len(), 3);
    let mut helped = ifrit.clone();
    helped.skill.atk_pct += 0.14;
    helped.extras.iter_mut().for_each(|extra| extra.profile.atk_pct += 0.14);
    assert!(near(dps(&battle, &ifrit.id), helped.skill_dps(&enemy)));
    assert!(dps(&battle, &ifrit.id) > ifrit.skill_dps(&enemy));

    // Gone with her.
    event(&mut battle, BattleEvent::Retreated { op: ifrit.id.clone() });
    assert!(near(dps(&battle, &eyja.id), eyja.skill_dps(&enemy)));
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
