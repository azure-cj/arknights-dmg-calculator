//! What operators do for each other's damage: more ATK or attack speed for
//! their allies, and an enemy that takes more damage or has less DEF or RES.
//!
//! An [`Aura`] is one such effect of one operator. The battle tracker works
//! out, for every operator, how the auras that are on right now change its
//! attacks and the enemy it hits ([`views`]).
//!
//! How effects add up:
//!
//! - ATK % and attack speed from different auras add up.
//! - Inspiration (flat ATK) doesn't stack: the highest counts. It's added
//!   after the percentages. Bards give it and don't take it.
//! - "Takes more damage" doesn't stack either: the highest counts, of each
//!   kind (all damage, Physical only, Arts only). The kinds multiply. That
//!   goes for an operator's own too: where its own numbers hold one already,
//!   an ally's only counts for what it's stronger by.
//! - DEF and RES go down by the flat amounts first, then by each percentage
//!   in turn.
//!
//! Where an operator has to stand for an aura to reach isn't known, so every
//! aura reaches everyone it could.

use serde::{Deserialize, Serialize};

use crate::battle::OperatorSetup;
use crate::damage::{AttackProfile, DamageType, Enemy, RES_MAX};

/// While an aura is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuraWhen {
    /// The whole battle, with its operator in the squad.
    Squad,
    /// While its operator is on the field.
    #[default]
    Field,
    /// While its operator's skill is on.
    Skill,
}

/// Whom an aura reaches.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// The operators on the field.
    #[default]
    Allies,
    /// Those of them in this group: a class, a branch or a faction, by the
    /// game's name for it ([`OperatorSetup::groups`]).
    Group(String),
    /// The enemy the damage is counted against.
    Enemy,
}

/// What an aura changes. Everything is 0 for "nothing".
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TeamEffect {
    /// "+X% ATK": 0.2 is +20%.
    pub atk_pct: f64,
    /// Inspiration: ATK added after the percentages.
    pub inspire: f64,
    /// "+X ASPD".
    pub aspd: f64,
    /// The enemy takes this much more damage of every kind: 0.3 is +30%.
    pub fragile: f64,
    /// The same, for Physical and for Arts damage only.
    pub physical_taken: f64,
    pub arts_taken: f64,
    /// The enemy's DEF goes down by this part (0.4 is -40%) and this much.
    pub def_pct: f64,
    pub def_flat: f64,
    /// The same for its RES.
    pub res_pct: f64,
    pub res_flat: f64,
}

impl TeamEffect {
    /// The effect `by` times as strong.
    pub fn times(&self, by: f64) -> Self {
        Self {
            atk_pct: self.atk_pct * by,
            inspire: self.inspire * by,
            aspd: self.aspd * by,
            fragile: self.fragile * by,
            physical_taken: self.physical_taken * by,
            arts_taken: self.arts_taken * by,
            def_pct: self.def_pct * by,
            def_flat: self.def_flat * by,
            res_pct: self.res_pct * by,
            res_flat: self.res_flat * by,
        }
    }
}

/// One thing one operator does for the others' damage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Aura {
    /// The talent or skill it comes from, for saying what's counted.
    pub name: String,
    pub when: AuraWhen,
    pub reach: Reach,
    /// Its own operator gets it too. Mostly not: what a talent or skill does
    /// for its owner is in the owner's attack profiles already.
    pub own: bool,
    pub effect: TeamEffect,
}

/// What the auras that are on come to for one operator.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Boost {
    atk_pct: f64,
    inspire: f64,
    aspd: f64,
    fragile: f64,
    physical_taken: f64,
    arts_taken: f64,
    def_flat: f64,
    /// What's left of the DEF after the percentages: 1 is all of it.
    def_left: f64,
    res_flat: f64,
    res_left: f64,
}

impl Boost {
    fn add(&mut self, e: &TeamEffect) {
        self.atk_pct += e.atk_pct;
        self.inspire = self.inspire.max(e.inspire);
        self.aspd += e.aspd;
        self.fragile = self.fragile.max(e.fragile);
        self.physical_taken = self.physical_taken.max(e.physical_taken);
        self.arts_taken = self.arts_taken.max(e.arts_taken);
        self.def_flat += e.def_flat;
        self.def_left *= 1.0 - e.def_pct.clamp(0.0, 1.0);
        self.res_flat += e.res_flat;
        self.res_left *= 1.0 - e.res_pct.clamp(0.0, 1.0);
    }

    fn enemy(&self, enemy: &Enemy) -> Enemy {
        Enemy {
            def: (enemy.def - self.def_flat).max(0.0) * self.def_left,
            res: ((enemy.res - self.res_flat).max(0.0) * self.res_left).min(RES_MAX),
        }
    }

    /// `own` is what the operator's numbers hold of its own doing already.
    fn profile(&self, profile: &mut AttackProfile, own: &Boost) {
        profile.atk_pct += self.atk_pct;
        profile.inspire += self.inspire;
        profile.aspd += self.aspd;
        let kind = |boost: &Boost| match profile.damage_type {
            DamageType::Physical => boost.physical_taken,
            DamageType::Arts => boost.arts_taken,
            DamageType::True => 0.0,
        };
        // Only the strongest counts, and the operator's own is in already.
        let more = |others: f64, own: f64| (1.0 + others.max(own)) / (1.0 + own);
        profile.damage_mult *= more(self.fragile, own.fragile) * more(kind(self), kind(own));
    }
}

/// The branch that gives Inspiration, and isn't given it.
const BARD: &str = "bard";

/// An operator as the tracker knows it right now.
pub(crate) struct Member<'a> {
    pub setup: &'a OperatorSetup,
    pub on_field: bool,
    pub skill_on: bool,
}

/// Each operator's setup and the enemy it hits, with the auras that are on
/// right now counted in; and those auras' names, each with its operator's.
pub(crate) fn views(squad: &[Member], enemy: &Enemy) -> (Vec<(OperatorSetup, Enemy)>, Vec<String>) {
    let on = |from: &Member, aura: &Aura| match aura.when {
        AuraWhen::Squad => true,
        AuraWhen::Field => from.on_field,
        AuraWhen::Skill => from.on_field && from.skill_on,
    };
    let reaches = |aura: &Aura, to: &Member| match &aura.reach {
        Reach::Allies | Reach::Enemy => true,
        Reach::Group(group) => to.setup.groups.iter().any(|g| g == group),
    };
    let active: Vec<(usize, &Aura)> = (squad.iter().enumerate())
        .flat_map(|(i, from)| from.setup.auras.iter().filter(move |aura| on(from, aura)).map(move |aura| (i, aura)))
        .collect();
    // The ones that reach someone on the field are the ones to name.
    let mut reached = vec![false; active.len()];
    let views = (squad.iter().enumerate())
        .map(|(i, to)| {
            let blank = Boost { def_left: 1.0, res_left: 1.0, ..Boost::default() };
            let (mut boost, mut own) = (blank, blank);
            for (at, (from, aura)) in active.iter().enumerate() {
                if *from == i && !aura.own {
                    // In its own numbers already.
                    own.add(&aura.effect);
                } else if reaches(aura, to) {
                    boost.add(&aura.effect);
                    reached[at] |= to.on_field;
                }
            }
            if to.setup.groups.iter().any(|group| group == BARD) {
                boost.inspire = 0.0;
            }
            let mut setup = to.setup.clone();
            let extras = setup.extras.iter_mut().map(|extra| &mut extra.profile);
            let rest = [Some(&mut setup.normal), Some(&mut setup.skill), setup.burst.as_mut(), setup.proc_skill.as_mut().map(|p| &mut p.profile)];
            for profile in rest.into_iter().flatten().chain(extras) {
                boost.profile(profile, &own);
            }
            (setup, boost.enemy(enemy))
        })
        .collect();
    let named = active.iter().zip(&reached).filter(|(_, reached)| **reached);
    let names = named.map(|((from, aura), _)| format!("{}: {}", squad[*from].setup.name, aura.name)).collect();
    (views, names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(id: &str, atk: f64, groups: &[&str], auras: Vec<Aura>) -> OperatorSetup {
        OperatorSetup {
            id: id.into(),
            name: id.to_uppercase(),
            skill: AttackProfile { base_atk: atk, ..AttackProfile::default() },
            groups: groups.iter().map(|g| g.to_string()).collect(),
            auras,
            ..OperatorSetup::default()
        }
    }

    fn aura(when: AuraWhen, reach: Reach, effect: TeamEffect) -> Aura {
        Aura { name: "Aura".into(), when, reach, own: false, effect }
    }

    fn on_field(setups: &[OperatorSetup]) -> Vec<Member<'_>> {
        setups.iter().map(|setup| Member { setup, on_field: true, skill_on: true }).collect()
    }

    const ENEMY: Enemy = Enemy { def: 1000.0, res: 50.0 };

    #[test]
    fn nothing_changes_without_auras() {
        let squad = [setup("a", 1000.0, &[], Vec::new()), setup("b", 500.0, &[], Vec::new())];
        let (views, names) = views(&on_field(&squad), &ENEMY);
        assert!(names.is_empty());
        assert_eq!(views, [(squad[0].clone(), ENEMY), (squad[1].clone(), ENEMY)]);
    }

    #[test]
    fn an_aura_reaches_its_group_and_not_its_own_operator() {
        let casters = aura(AuraWhen::Squad, Reach::Group("CASTER".into()), TeamEffect { atk_pct: 0.2, ..TeamEffect::default() });
        let squad = [setup("a", 1000.0, &["CASTER"], vec![casters]), setup("b", 1000.0, &["CASTER", "funnel"], Vec::new()), setup("c", 1000.0, &["SNIPER"], Vec::new())];
        let (views, names) = views(&on_field(&squad), &ENEMY);
        assert_eq!(views.iter().map(|(s, _)| s.skill.atk_pct).collect::<Vec<_>>(), [0.0, 0.2, 0.0]);
        assert_eq!(names, ["A: Aura"]);
        // One that reaches nobody on the field isn't named.
        let alone = [Member { setup: &squad[0], on_field: true, skill_on: true }, Member { setup: &squad[1], on_field: false, skill_on: false }];
        assert!(super::views(&alone, &ENEMY).1.is_empty());

        // Unless it says that its own operator gets it too.
        let mut own = squad.clone();
        own[0].auras[0].own = true;
        assert_eq!(views_of(&own).0, [0.2, 0.2, 0.0]);
    }

    /// ATK % and the enemy's DEF for each operator.
    fn views_of(squad: &[OperatorSetup]) -> (Vec<f64>, Vec<f64>) {
        let (views, _) = views(&on_field(squad), &ENEMY);
        (views.iter().map(|(s, _)| s.skill.atk_pct).collect(), views.iter().map(|(_, e)| e.def).collect())
    }

    #[test]
    fn an_aura_is_on_only_while_it_says() {
        let all = |when| aura(when, Reach::Allies, TeamEffect { aspd: 10.0, ..TeamEffect::default() });
        let squad = [setup("a", 1.0, &[], vec![all(AuraWhen::Squad), all(AuraWhen::Field), all(AuraWhen::Skill)]), setup("b", 1.0, &[], Vec::new())];
        let aspd = |on_field: bool, skill_on: bool| {
            let members = [Member { setup: &squad[0], on_field, skill_on }, Member { setup: &squad[1], on_field: true, skill_on: false }];
            views(&members, &ENEMY).0[1].0.skill.aspd
        };
        assert_eq!((aspd(false, false), aspd(true, false), aspd(true, true)), (110.0, 120.0, 130.0));
        // A skill can't be on with its operator off the field.
        assert_eq!(aspd(false, true), 110.0);
    }

    #[test]
    fn percentages_add_up_and_the_highest_inspiration_counts() {
        let give = |atk_pct, inspire| aura(AuraWhen::Field, Reach::Allies, TeamEffect { atk_pct, inspire, ..TeamEffect::default() });
        let squad = [setup("a", 1000.0, &[], vec![give(0.1, 300.0)]), setup("b", 1000.0, &[], vec![give(0.25, 500.0)]), setup("c", 1000.0, &[], Vec::new())];
        let (views, _) = views(&on_field(&squad), &Enemy::default());
        let c = &views[2].0.skill;
        assert!((c.atk_pct - 0.35).abs() < 1e-12);
        assert_eq!(c.inspire, 500.0);
        // Inspiration comes after the percentages.
        assert!((c.final_atk() - (1000.0 * 1.35 + 500.0)).abs() < 1e-9);
        // The givers get each other's.
        assert_eq!((views[0].0.skill.inspire, views[1].0.skill.inspire), (500.0, 300.0));
    }

    #[test]
    fn the_enemy_is_weakened_for_everyone_but_whoever_counts_it_already() {
        let weaken = |effect| aura(AuraWhen::Field, Reach::Enemy, effect);
        let shred = weaken(TeamEffect { def_pct: 0.5, def_flat: 200.0, res_pct: 0.4, res_flat: 20.0, ..TeamEffect::default() });
        let more = weaken(TeamEffect { def_pct: 0.2, ..TeamEffect::default() });
        let squad = [setup("a", 1.0, &[], vec![shred]), setup("b", 1.0, &[], vec![more]), setup("c", 1.0, &[], Vec::new())];
        let (views, _) = views(&on_field(&squad), &ENEMY);
        // Flat first, then each percentage in turn.
        assert_eq!(views[2].1, Enemy { def: (1000.0 - 200.0) * 0.5 * 0.8, res: (50.0 - 20.0) * 0.6 });
        // Each one's own is in its own attacks already.
        assert_eq!((views[0].1.def, views[1].1.def), (800.0, 400.0));
    }

    #[test]
    fn bards_are_not_inspired() {
        let give = aura(AuraWhen::Field, Reach::Allies, TeamEffect { inspire: 400.0, atk_pct: 0.1, ..TeamEffect::default() });
        let squad = [setup("a", 1.0, &["SUPPORT", "bard"], vec![give.clone()]), setup("b", 1.0, &["SUPPORT", "bard"], vec![give]), setup("c", 1.0, &["SUPPORT"], Vec::new())];
        let (views, _) = views(&on_field(&squad), &ENEMY);
        assert_eq!(views.iter().map(|(s, _)| s.skill.inspire).collect::<Vec<_>>(), [0.0, 0.0, 400.0]);
        // The rest reaches them like anyone.
        assert_eq!(views[0].0.skill.atk_pct, 0.1);
    }

    #[test]
    fn an_allys_weakening_counts_only_for_what_it_adds_to_ones_own() {
        // Each one's own numbers hold its own weakening, as multiplied in by whoever built them.
        let weakens = |id: &str, damage_type, fragile: f64, arts_taken: f64| {
            let effect = TeamEffect { fragile, arts_taken, ..TeamEffect::default() };
            let own = (1.0 + fragile) * if damage_type == DamageType::Arts { 1.0 + arts_taken } else { 1.0 };
            OperatorSetup { skill: AttackProfile { damage_type, damage_mult: own, ..AttackProfile::default() }, ..setup(id, 1.0, &[], vec![aura(AuraWhen::Field, Reach::Enemy, effect)]) }
        };
        let mult = |squad: &[OperatorSetup]| views(&on_field(squad), &ENEMY).0.iter().map(|(s, _)| (s.skill.damage_mult * 1e6).round() / 1e6).collect::<Vec<_>>();
        let (physical, arts) = (DamageType::Physical, DamageType::Arts);
        // By itself nothing changes.
        assert_eq!(mult(&[weakens("a", physical, 0.3, 0.0)]), [1.3]);
        // A weaker one from an ally changes nothing; a stronger one counts in place of one's own, not on top.
        assert_eq!(mult(&[weakens("a", physical, 0.3, 0.0), weakens("b", physical, 0.2, 0.0)]), [1.3, 1.3]);
        assert_eq!(mult(&[weakens("a", physical, 0.3, 0.0), weakens("b", physical, 0.4, 0.0)]), [1.4, 1.4]);
        // Another kind multiplies, for those it's the kind of.
        let squad = [weakens("a", physical, 0.3, 0.0), weakens("b", arts, 0.0, 0.5), weakens("c", arts, 0.0, 0.0)];
        assert_eq!(mult(&squad), [1.3, 1.95, 1.95]);
    }

    #[test]
    fn only_the_strongest_of_each_kind_of_more_damage_taken_counts() {
        let weaken = |effect| aura(AuraWhen::Field, Reach::Enemy, effect);
        let squad = [
            setup("a", 1.0, &[], vec![weaken(TeamEffect { fragile: 0.3, arts_taken: 0.15, ..TeamEffect::default() })]),
            setup("b", 1.0, &[], vec![weaken(TeamEffect { fragile: 0.2, arts_taken: 0.5, physical_taken: 0.1, ..TeamEffect::default() })]),
            OperatorSetup { skill: AttackProfile { damage_type: DamageType::Arts, ..AttackProfile::default() }, burst: Some(AttackProfile::default()), ..setup("c", 1.0, &[], Vec::new()) },
        ];
        let (views, _) = views(&on_field(&squad), &ENEMY);
        let c = &views[2].0;
        assert!((c.skill.damage_mult - 1.3 * 1.5).abs() < 1e-12);
        assert!((c.burst.as_ref().unwrap().damage_mult - 1.3 * 1.1).abs() < 1e-12);
    }
}
