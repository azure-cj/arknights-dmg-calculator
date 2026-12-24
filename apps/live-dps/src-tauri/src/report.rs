//! The numbers the screens show for one operator and build. Mirrors what
//! `akdata show` prints.

use dps_core::{Aura, AuraWhen, DamageType, Enemy, HitWhen, OperatorSetup, Reach};
use dps_data::{BuildChoice, OperatorData, SkillKind, SkillLevel, SpRecovery, TalentUpgrade, TalentWhen};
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
    /// A talent counted in normal attacks isn't fully modeled, so
    /// `normal_dps` is an estimate.
    pub normal_approx: bool,
    /// One row per skill, in game order.
    pub skills: Vec<SkillRow>,
    /// One row per talent that can change damage, in game order, and one
    /// for the class trait where that's counted.
    pub talents: Vec<TalentRow>,
    /// What this build does for its teammates' damage in live mode.
    pub team: Vec<TeamRow>,
    /// What the squad list shows for this build.
    pub headline: Headline,
}

#[derive(Serialize)]
pub struct Stats {
    pub hp: f64,
    /// ATK for normal attacks, with talents counted.
    pub atk: f64,
    pub def: f64,
    pub res: f64,
    /// Seconds between normal attacks, after attack speed.
    pub interval: f64,
    /// Attack speed for normal attacks, with talents counted.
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
    /// Some of the skill's or a counted talent's effects aren't modeled, so
    /// the number is an estimate.
    pub approx: bool,
}

#[derive(Serialize)]
pub struct TalentRow {
    /// Index into the operator's talents, used to turn situational ones on.
    pub index: usize,
    pub name: String,
    /// The text of the version this build has, or of the first version while
    /// the talent is locked.
    pub description: String,
    /// `always`, `skill` (only while a skill is active), `no-skill` (only
    /// while none is), `situational` (counted only when turned on), `others`
    /// (only buffs other operators) or `locked`.
    pub when: &'static str,
    /// Whether it changes the numbers shown for this build.
    pub counted: bool,
    /// `full`, `partial` (some effects aren't modeled) or `none`.
    pub modeled: &'static str,
    /// For locked talents, what unlocks them, e.g. "E1 Lv30".
    pub unlock: String,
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
    let gaps = talent_gaps(op, c);
    let normal_approx = gaps.normal && op.deals_damage;
    let skills: Vec<SkillRow> = (0..op.skills.len()).map(|i| skill_row(op, c, enemy, i, gaps)).collect();
    let headline = headline(op, c, &skills);
    Ok(Report {
        stats: Stats {
            hp: stats.max_hp,
            atk: setup.normal.final_atk(),
            def: stats.def,
            res: stats.res,
            interval: setup.normal.attack_interval(),
            aspd: setup.normal.effective_aspd(),
        },
        normal_dps,
        normal_approx,
        skills,
        talents: talent_rows(op, c),
        team: setup.auras.iter().map(team_row).collect(),
        headline,
    })
}

/// One thing a build does for its teammates, in words.
#[derive(Serialize)]
pub struct TeamRow {
    /// The talent or skill it comes from.
    pub name: String,
    /// "On the field", "During the skill" or "All battle".
    pub when: &'static str,
    /// "Casters: ATK +16%".
    pub text: String,
}

fn team_row(aura: &Aura) -> TeamRow {
    let e = &aura.effect;
    let pct = |part: f64| format!("{}%", short(part * 100.0));
    let mut parts: Vec<String> = Vec::new();
    let mut add = |on: bool, text: String| {
        if on {
            parts.push(text);
        }
    };
    add(e.atk_pct > 0.0, format!("ATK +{}", pct(e.atk_pct)));
    add(e.inspire > 0.0, format!("ATK +{} (Inspiration)", e.inspire.round()));
    add(e.aspd > 0.0, format!("attack speed +{}", short(e.aspd)));
    add(e.fragile > 0.0, format!("takes {} more damage", pct(e.fragile)));
    add(e.physical_taken > 0.0, format!("takes {} more Physical damage", pct(e.physical_taken)));
    add(e.arts_taken > 0.0, format!("takes {} more Arts damage", pct(e.arts_taken)));
    add(e.def_pct > 0.0, format!("DEF -{}", pct(e.def_pct)));
    add(e.def_flat > 0.0, format!("DEF -{}", short(e.def_flat)));
    add(e.res_pct > 0.0, format!("RES -{}", pct(e.res_pct)));
    add(e.res_flat > 0.0, format!("RES -{}", short(e.res_flat)));
    let who = match &aura.reach {
        Reach::Allies => "Allies".to_owned(),
        Reach::Enemy => "The enemy".to_owned(),
        Reach::Group(group) => group_name(group),
    };
    let when = match aura.when {
        AuraWhen::Squad => "All battle",
        AuraWhen::Field => "On the field",
        AuraWhen::Skill => "During the skill",
    };
    TeamRow { name: aura.name.clone(), when, text: format!("{who}: {}", parts.join(", ")) }
}

/// A group's name for the player, from the game's id for it.
fn group_name(group: &str) -> String {
    let known = match group {
        "PIONEER" => "Vanguards",
        "WARRIOR" => "Guards",
        "TANK" => "Defenders",
        "SNIPER" => "Snipers",
        "CASTER" => "Casters",
        "MEDIC" => "Medics",
        "SUPPORT" => "Supporters",
        "SPECIAL" => "Specialists",
        "MELEE" => "Melee operators",
        "RANGED" => "Ranged operators",
        "ammo" => "Operators with an ammo skill",
        "abyssal" => "Abyssal Hunters",
        "student" => "Ursus Student Self-Governing Group",
        "rhodes" => "Rhodes Island operators",
        "minos" => "Minos operators",
        "sargon" => "Sargon operators",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    match group.strip_prefix("TIER_") {
        Some(stars) => format!("{stars}-star operators"),
        None => {
            // A faction's id is its name without the capital.
            let mut name = group.to_owned();
            if let Some(first) = name.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            format!("{name} operators")
        }
    }
}

/// Which numbers a counted talent makes approximate, because some of its
/// effects aren't modeled.
#[derive(Clone, Copy, Default)]
struct TalentGaps {
    normal: bool,
    skill: bool,
}

fn talent_gaps(op: &OperatorData, c: &BuildChoice) -> TalentGaps {
    let mut gaps = TalentGaps::default();
    for (i, talent) in op.unlocked_talents(c).filter(|(_, t)| !t.unhandled.is_empty()) {
        let (outside_skill, during_skill) = talent.when.counts(c.talents_on.contains(&i));
        gaps.normal |= outside_skill;
        gaps.skill |= during_skill;
    }
    gaps
}

/// The class trait as one more row after the talents, where it's counted:
/// a situational one is switched like a situational talent.
fn trait_row(op: &OperatorData, c: &BuildChoice) -> Option<TalentRow> {
    let class = op.class_trait.as_ref()?;
    let asks = if class.asks.is_empty() { String::new() } else { format!("Turn on when: {}. ", class.asks.to_lowercase()) };
    // Some skills' numbers hold the trait already, or aren't the operator's own attack.
    let apart = op.chosen_skill(c).ok().flatten().is_some_and(|(_, level)| level.trait_in);
    let apart = if apart && !class.asks.is_empty() { "It doesn't change the chosen skill's number. " } else { "" };
    Some(TalentRow {
        index: op.trait_switch(),
        name: "Class trait".to_owned(),
        description: format!("{asks}{apart}{}", class.description),
        when: when_name(class.when),
        counted: op.counted_trait(c).is_some() && op.deals_damage,
        modeled: "full",
        unlock: String::new(),
    })
}

fn talent_rows(op: &OperatorData, c: &BuildChoice) -> Vec<TalentRow> {
    let talents = op.talents.iter().enumerate();
    talents
        .filter_map(|(index, talent)| {
            let unlocked = talent.upgrade_for(c.elite, c.level, c.potential);
            let shown = unlocked.or(talent.upgrades.first())?;
            let modeled = match (shown.unhandled.is_empty(), shown.effects.is_none()) {
                (true, _) => "full",
                (false, false) => "partial",
                (false, true) => "none",
            };
            let (when, counted, unlock) = match unlocked {
                None => ("locked", false, unlock_text(shown)),
                Some(u) => {
                    let (outside_skill, during_skill) = u.when.counts(c.talents_on.contains(&index));
                    let counted = (outside_skill || during_skill) && modeled != "none" && op.deals_damage;
                    (when_name(u.when), counted, String::new())
                }
            };
            Some(TalentRow {
                index,
                name: talent.name.clone(),
                description: shown.description.clone(),
                when,
                counted,
                modeled,
                unlock,
            })
        })
        .chain(trait_row(op, c))
        .collect()
}

fn when_name(when: TalentWhen) -> &'static str {
    match when {
        TalentWhen::Always => "always",
        TalentWhen::DuringSkill => "skill",
        TalentWhen::OutsideSkill => "no-skill",
        TalentWhen::Situational => "situational",
        TalentWhen::OthersOnly => "others",
    }
}

/// e.g. "E1 Lv30" or "E2 · potential 5".
fn unlock_text(u: &TalentUpgrade) -> String {
    let mut text = format!("E{}", u.unlock_elite);
    if u.unlock_level > 1 {
        text.push_str(&format!(" Lv{}", u.unlock_level));
    }
    if u.potential > 1 {
        text.push_str(&format!(" · potential {}", u.potential));
    }
    text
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
fn skill_row(op: &OperatorData, c: &BuildChoice, enemy: &Enemy, index: usize, gaps: TalentGaps) -> SkillRow {
    let skill = &op.skills[index];
    let mut row = SkillRow {
        name: skill.name.clone(),
        kind: "locked",
        value: None,
        unit: String::new(),
        detail: String::new(),
        approx: false,
    };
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
    // Next-attack skills build on normal attacks; the rest on the
    // during-skill numbers.
    let talent_gap = if l.kind == SkillKind::Proc { gaps.normal } else { gaps.skill };
    row.approx = !l.unhandled.is_empty() || talent_gap;
    let (value, unit) = match l.kind {
        SkillKind::Timed | SkillKind::Ammo => (Some(while_on(&setup, l, enemy)), "DPS while on"),
        SkillKind::Passive if l.duration > 0.0 => (Some(while_on(&setup, l, enemy)), "DPS after placing"),
        SkillKind::Passive => (None, "always on, not counted"),
        SkillKind::Proc | SkillKind::Burst => (setup.burst_damage(enemy), "damage per use"),
        SkillKind::Utility => (None, "no damage change"),
    };
    if !op.deals_damage && value.is_none_or(|v| v <= 0.0) {
        row.unit = "heals or supports, not counted".into();
        row.approx = false;
        return row;
    }
    row.value = value;
    row.unit = unit.into();
    row
}

/// DPS while the skill is on, with what it deals at once at its start and
/// end spread over its time.
fn while_on(setup: &OperatorSetup, l: &SkillLevel, enemy: &Enemy) -> f64 {
    let once = setup.once_damage(HitWhen::Start, enemy) + setup.once_damage(HitWhen::End, enemy);
    setup.skill_dps(enemy) + if l.duration > 0.0 { once / l.duration } else { 0.0 }
}

fn headline(op: &OperatorData, c: &BuildChoice, skills: &[SkillRow]) -> Headline {
    if let Some((i, row)) = c.skill.and_then(|i| skills.get(i).map(|row| (i, row))) {
        if let Some(value) = row.value {
            let slot = format!("S{}", i + 1);
            let label = match row.kind {
                "instant" | "next-attack" => format!("per {slot} use"),
                _ => format!("{slot} DPS"),
            };
            return Headline { value: Some(value), label, approx: row.approx };
        }
    }
    if !op.deals_damage {
        let label = if op.profession == "MEDIC" { "Healer" } else { "No damage" };
        return Headline { value: None, label: label.into(), approx: false };
    }
    // Only skills count.
    Headline { value: None, label: "No skill damage".into(), approx: false }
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
    fn talent_unlocks_read_simply() {
        let upgrade = |unlock_elite, unlock_level, potential| TalentUpgrade {
            unlock_elite,
            unlock_level,
            potential,
            description: String::new(),
            effects: Default::default(),
            when: TalentWhen::Always,
            unhandled: Vec::new(),
        };
        assert_eq!(unlock_text(&upgrade(2, 1, 1)), "E2");
        assert_eq!(unlock_text(&upgrade(1, 30, 1)), "E1 Lv30");
        assert_eq!(unlock_text(&upgrade(2, 1, 5)), "E2 · potential 5");
    }

    #[test]
    fn what_a_build_gives_the_team_reads_simply() {
        use dps_core::TeamEffect;
        let row = |when, reach, effect| team_row(&Aura { name: "Song".into(), when, reach, own: false, effect });
        let casters = row(AuraWhen::Field, Reach::Group("CASTER".into()), TeamEffect { atk_pct: 0.16, aspd: 8.0, ..TeamEffect::default() });
        assert_eq!((casters.name.as_str(), casters.when, casters.text.as_str()), ("Song", "On the field", "Casters: ATK +16%, attack speed +8"));
        let inspired = row(AuraWhen::Skill, Reach::Allies, TeamEffect { inspire: 629.6, ..TeamEffect::default() });
        assert_eq!((inspired.when, inspired.text.as_str()), ("During the skill", "Allies: ATK +630 (Inspiration)"));
        let weak = TeamEffect { fragile: 0.23, arts_taken: 0.55, def_pct: 0.6, def_flat: 300.0, res_pct: 0.44, res_flat: 20.0, ..TeamEffect::default() };
        let enemy = row(AuraWhen::Squad, Reach::Enemy, weak);
        assert_eq!(enemy.when, "All battle");
        assert_eq!(enemy.text, "The enemy: takes 23% more damage, takes 55% more Arts damage, DEF -60%, DEF -300, RES -44%, RES -20");
        assert_eq!(group_name("TIER_3"), "3-star operators");
        assert_eq!(group_name("abyssal"), "Abyssal Hunters");
        assert_eq!(group_name("laterano"), "Laterano operators");
    }

    #[test]
    fn short_numbers() {
        assert_eq!(short(15.0), "15");
        assert_eq!(short(1.25), "1.3");
    }
}
