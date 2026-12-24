//! Raw game tables → [`GameData`].

use std::fmt;
use std::path::{Path, PathBuf};

use dps_core::{Attributes, DamageType, PhaseStats};
use serde::de::DeserializeOwned;

use crate::model::{
    Effects, GameData, ModuleData, OperatorData, SkillData, SkillKind, SkillLevel, SpRecovery, TalentData,
    TalentUpgrade, FORMAT,
};
use crate::fixes;
use crate::raw;
use crate::stages::{self, EnemyDatabase, StageTable, ZoneTable};
use crate::team;
use crate::text::{self, Owner};

pub const CHARACTER_TABLE: &str = "character_table.json";
pub const SKILL_TABLE: &str = "skill_table.json";
pub const UNIEQUIP_TABLE: &str = "uniequip_table.json";
pub const BATTLE_EQUIP_TABLE: &str = "battle_equip_table.json";
pub const STAGE_TABLE: &str = "stage_table.json";
pub const ZONE_TABLE: &str = "zone_table.json";
pub const ENEMY_DATABASE: &str = "enemy_database.json";
/// Every table the importer reads; [`crate::table_url`] says where from.
pub const TABLES: [&str; 7] =
    [CHARACTER_TABLE, SKILL_TABLE, UNIEQUIP_TABLE, BATTLE_EQUIP_TABLE, STAGE_TABLE, ZONE_TABLE, ENEMY_DATABASE];

/// Skill parameters that don't change the operator's own damage output.
const IGNORED_KEYS: &[&str] = &[
    "max_hp",
    "max_hp_ratio",
    "hp_ratio",
    "heal_scale",
    "hp_recovery_per_sec",
    "hp_recovery_per_sec_by_max_hp_ratio",
    "atk_to_hp_recovery_ratio",
    "block_cnt",
    "cost",
    "respawn_time",
    "taunt_level",
    "move_speed",
    "force",
    "stun",
    "sluggish",
    "sleep",
    "silence",
    "levitate",
    "cold",
    "frozen",
    "buff_prob",
    "damage_resistance",
    "one_minus_status_resistance",
    "status_resistance[limit]",
    "ability_range_forward_extend",
    "ability_range_radius",
    "range_radius",
    "projectile_range",
    "height_offset",
    "fly_height",
    "skill_max_trigger_time",
    "retrigger_cost",
    "talent_range_flag",
    "not_combat",
    "duration",
    "sp",
];

/// Talent parameters that only say when or how often an effect happens, or
/// change something other than damage dealt.
const TALENT_IGNORED_KEYS: &[&str] = &[
    "cnt",
    "count",
    "times",
    "delay",
    "sp_recovery_per_sec",
    "min_sp_recovery_per_sec",
    "min_hp_ratio",
    "min_def",
];

/// An ignored key or a variant of one (`sluggish_addition`, `stun_duration`).
fn is_ignored_key(key: &str) -> bool {
    IGNORED_KEYS.iter().any(|k| key == *k || key.strip_prefix(k).is_some_and(|rest| rest.starts_with('_')))
}

/// Parameters named like `defdown_duration`, `trigger_damage_count`,
/// `talent_range_flag` or `runtime_cost` are timings, counts, switches and DP
/// costs.
fn is_bookkeeping_key(key: &str) -> bool {
    key != "max_stack_cnt"
        && (["duration", "_cnt", "_count", "_num", "_flag", "_radius", "interval"].iter().any(|s| key.ends_with(s))
            || key.contains("cost"))
}

/// The raw tables for one server.
#[derive(Clone, Debug)]
pub struct Tables {
    pub characters: raw::CharacterTable,
    pub skills: raw::SkillTable,
    /// Module tables are optional; without them operators have no modules.
    pub uniequip: Option<raw::UniequipTable>,
    pub battle_equip: raw::BattleEquipTable,
    /// Optional too: without them there's no stage or enemy to pick.
    pub stages: Option<StageTable>,
    pub zones: ZoneTable,
    pub enemies: EnemyDatabase,
}

#[derive(Debug)]
pub enum LoadError {
    Io { path: PathBuf, source: std::io::Error },
    Json { path: PathBuf, source: serde_json::Error },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "can't read {}: {source}", path.display()),
            Self::Json { path, source } => write!(f, "{} isn't in the expected format: {source}", path.display()),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Json { source, .. } => Some(source),
        }
    }
}

pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, LoadError> {
    let bytes = std::fs::read(path).map_err(|source| LoadError::Io { path: path.to_owned(), source })?;
    serde_json::from_slice(&bytes).map_err(|source| LoadError::Json { path: path.to_owned(), source })
}

fn read_optional<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, LoadError> {
    if path.exists() {
        read_json(path).map(Some)
    } else {
        Ok(None)
    }
}

impl Tables {
    /// Reads the tables from `dir` (a folder holding the files in [`TABLES`]).
    pub fn load(dir: &Path) -> Result<Self, LoadError> {
        Ok(Self {
            characters: read_json(&dir.join(CHARACTER_TABLE))?,
            skills: read_json(&dir.join(SKILL_TABLE))?,
            uniequip: read_optional(&dir.join(UNIEQUIP_TABLE))?,
            battle_equip: read_optional(&dir.join(BATTLE_EQUIP_TABLE))?.unwrap_or_default(),
            stages: read_optional(&dir.join(STAGE_TABLE))?,
            zones: read_optional(&dir.join(ZONE_TABLE))?.unwrap_or_default(),
            enemies: read_optional(&dir.join(ENEMY_DATABASE))?.unwrap_or_default(),
        })
    }
}

/// Loads a bundle written by `akdata export`.
pub fn load_bundle(path: &Path) -> Result<GameData, LoadError> {
    read_json(path)
}

/// Converts the stages, the enemies, and every playable operator, sorted by name. Tokens, traps,
/// summons and unobtainable entries are skipped.
pub fn convert(server: &str, tables: &Tables) -> GameData {
    let mut operators: Vec<OperatorData> = tables
        .characters
        .iter()
        .filter(|(id, c)| is_playable(id, c))
        .map(|(id, c)| convert_operator(id, c, tables))
        .collect();
    operators.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    let stages = tables.stages.as_ref().map_or_else(Vec::new, |table| stages::stages(table, &tables.zones));
    GameData { format: FORMAT, server: server.to_owned(), operators, stages, enemies: stages::enemies(&tables.enemies) }
}

fn is_playable(id: &str, c: &raw::Character) -> bool {
    id.starts_with("char_")
        && !matches!(c.profession.as_str(), "TOKEN" | "TRAP")
        && !c.is_not_obtainable
        && !c.phases.is_empty()
}

fn convert_operator(id: &str, c: &raw::Character, tables: &Tables) -> OperatorData {
    let description = strip_tags(c.description.as_deref().unwrap_or(""));
    let damage_type = damage_type_of(&description).unwrap_or(DamageType::Physical);
    // "Normally does not attack" is about the time without a skill.
    let lower = description.to_lowercase();
    let never_attacks = (lower.contains("does not attack") && !lower.contains("normally does not attack"))
        || (description.contains("不攻击") && !description.contains("通常不攻击"));
    let deals_damage = !(c.profession == "MEDIC" && damage_type == DamageType::Physical) && !never_attacks;
    let charged_atk_pct = c
        .class_trait
        .iter()
        .filter(|_| c.sub_profession_id.as_deref() == Some("librator"))
        .flat_map(|t| t.candidates.iter())
        .filter_map(|v| v.blackboard.iter().find(|b| b.key == "atk"))
        .map(|b| b.value)
        .fold(0.0, f64::max);
    let trust_bonus = c
        .favor_key_frames
        .iter()
        .max_by_key(|f| f.level)
        .map(|f| attributes(&f.data))
        .unwrap_or_default();

    let mut op = OperatorData {
        id: id.to_owned(),
        name: c.name.clone(),
        rarity: parse_rarity(&c.rarity),
        profession: c.profession.clone(),
        sub_profession: c.sub_profession_id.clone().unwrap_or_default(),
        damage_type,
        deals_damage,
        charged_atk_pct,
        groups: team::groups_of(c),
        class_trait: team::class_trait(c),
        team: team::team_of(id, c, tables),
        phases: c.phases.iter().map(|p| phase_stats(p, trust_bonus)).collect(),
        potentials: c.potential_ranks.iter().map(potential_bonus).collect(),
        skills: c.skills.iter().filter_map(|s| convert_skill(s, tables)).collect(),
        modules: convert_modules(id, tables),
        talents: Vec::new(),
    };
    let owner = Owner { name: &op.name, class: op.class_name(), rarity: op.rarity };
    op.talents = convert_talents(&c.talents, &owner);
    // A drone the class brings is counted at its most from the first hit.
    if op.class_trait.as_ref().is_some_and(|t| !t.extras.is_empty()) {
        for level in op.skills.iter_mut().flat_map(|s| s.levels.iter_mut()).filter(|l| !l.trait_in && !l.no_attack) {
            level.unhandled.push("the drone is counted at its full damage; its build-up on the same enemy isn't".to_owned());
        }
    }
    op
}

/// Talents that change damage, each with its versions in game order. Hidden
/// talents (game mechanics with no text) are skipped.
fn convert_talents(talents: &[raw::Talent], owner: &Owner) -> Vec<TalentData> {
    talents
        .iter()
        .filter_map(|t| {
            let shown: Vec<_> = t.candidates.iter().filter(|c| !c.is_hide_talent).collect();
            let upgrades: Vec<TalentUpgrade> = shown.iter().map(|c| convert_talent_upgrade(c, owner)).collect();
            if upgrades.iter().all(|u| u.effects.is_none() && u.unhandled.is_empty()) {
                return None;
            }
            let name = shown.iter().rev().find_map(|c| c.name.clone()).unwrap_or_default();
            Some(TalentData { name, upgrades })
        })
        .collect()
}

fn convert_talent_upgrade(c: &raw::TalentCandidate, owner: &Owner) -> TalentUpgrade {
    let description = strip_tags(c.description.as_deref().unwrap_or("")).trim().to_owned();
    let (effects, unhandled) = talent_effects(&c.blackboard, &description);
    TalentUpgrade {
        unlock_elite: parse_phase(&c.unlock_condition.phase),
        unlock_level: c.unlock_condition.level,
        potential: c.required_potential_rank.saturating_add(1).min(6),
        when: text::talent_when(&description, owner, &effects),
        description,
        effects,
        unhandled,
    }
}

/// Reads a talent's parameters. Talents reuse skill parameter names, but what
/// some of them mean depends on the text:
///
/// - with a `prob` and text like "chance to increase ATK to 160%", `atk_scale`
///   (or `atk`) is a critical hit;
/// - an `atk_scale` of 100% or less, or one the text calls "additional", is a
///   separate hit, which isn't modeled;
/// - `atk` of 2 or more is flat ATK ("ATK +30"), and a `damage_scale` under 1
///   with "more damage" is a bonus ("+15%" stored as 0.15);
/// - negative `atk`/`attack_speed` aimed at enemies are debuffs on them, and
///   negative `def`/`magic_resistance` aimed at enemies work like ignoring DEF/RES;
/// - a value for a stat the text never mentions is the game's bookkeeping.
fn talent_effects(board: &[raw::Blackboard], description: &str) -> (Effects, Vec<String>) {
    // A talent that never mentions damage can't change it, whatever its
    // parameters are (DP, summons, healing, damage taken).
    if !text::about_damage(description) {
        return (Effects::default(), Vec::new());
    }
    // `attack@atk` and `talent@atk` repeat `atk` for the game's scripts.
    let mut params: Vec<(&str, f64)> = Vec::new();
    for b in board.iter() {
        let key = ["attack@", "talent@"].iter().find_map(|p| b.key.strip_prefix(p)).unwrap_or(&b.key);
        if !params.iter().any(|(k, _)| *k == key) {
            params.push((key, b.value));
        }
    }
    let get = |key: &str| params.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    let lower = text::normalize(description);
    let says = |words: &[&str]| words.iter().any(|w| text::has_word(&lower, w));
    let says_atk = says(&["atk", "damage"]);
    let says_aspd = says(&["aspd"]) || lower.contains("attack speed");
    let says_def = says(&["def"]);
    let says_res = says(&["res"]) || lower.contains("resistance");

    let prob = get("prob").or_else(|| get("prob1"));
    let boost = text::chance_to_boost(description);
    let chance = lower.contains("chance");
    let stacks = get("max_stack_cnt").filter(|n| *n >= 1.0).unwrap_or(1.0);
    let at_enemies = text::aims_at_enemies(description);
    // A chance-based effect that lasts ("for 5 seconds") is up more often
    // than its chance says.
    let lasting = params.iter().any(|(k, v)| k.ends_with("duration") && *v > 0.0);

    let mut e = Effects::default();
    let mut unhandled: Vec<String> = Vec::new();
    let mut applied: Vec<&str> = Vec::new();
    let (mut used_prob, mut used_stacks, mut rough_prob) = (false, false, false);
    // Averages a debuff or DEF/RES ignore that only happens by chance. Damage
    // isn't linear in DEF, so the average is approximate.
    let by_chance = |v: f64| match prob {
        Some(p) if chance => (v * p, true),
        _ => (v, false),
    };
    for &(key, v) in &params {
        match key {
            "atk" | "min_atk" | "atk_scale" if !says_atk => {}
            "attack_speed" | "min_attack_speed" if !says_aspd => {}
            "base_attack_time" if !lower.contains("interval") => {}
            "def_penetrate" | "def_penetrate_fixed" if !says_def => {}
            "magic_resist_penetrate" | "magic_resist_penetrate_fixed" if !says_res => {}
            "damage_scale" if !(says_atk || lower.contains("fragil")) => {}

            "atk" | "attack_speed" if v < 0.0 && at_enemies => {}
            // "Gains up to +52% ATK Tenacity" has only a minimum; with a
            // maximum too the bonus scales between them.
            "min_atk" if get("max_atk").is_some() => unhandled.push(key.to_owned()),
            "atk" | "min_atk" if v.abs() >= 2.0 => {
                e.atk_flat += v * stacks;
                used_stacks = true;
                applied.push(key);
            }
            "atk" if prob.is_some() && boost => {
                e.crit_chance = prob.unwrap_or_default();
                e.crit_scale = 1.0 + v;
                used_prob = true;
                applied.push(key);
            }
            "atk" | "min_atk" => {
                e.atk_pct += v * stacks;
                used_stacks = true;
                applied.push(key);
            }
            "attack_speed" | "min_attack_speed" => {
                e.aspd += v * stacks;
                used_stacks = true;
                applied.push(key);
            }
            "base_attack_time" => {
                e.interval_delta += v;
                applied.push(key);
            }
            "atk_scale" if v <= 1.0 => unhandled.push(key.to_owned()),
            "atk_scale" if prob.is_some() && boost => {
                e.crit_chance = prob.unwrap_or_default();
                e.crit_scale = v;
                used_prob = true;
                applied.push(key);
            }
            "atk_scale" if text::is_extra_hit(description) => unhandled.push(key.to_owned()),
            "atk_scale" => {
                e.atk_scale *= v;
                applied.push(key);
            }
            "damage_scale" if text::is_separate_hit(description) => unhandled.push(key.to_owned()),
            "damage_scale" => {
                let more = lower.contains("more") || lower.contains('+') || lower.contains("increase");
                let bonus = if v < 1.0 && more { v } else { v - 1.0 } * stacks;
                used_stacks = true;
                match prob {
                    // Damage multipliers are linear, so averaging them over
                    // the chance is exact unless the effect lasts.
                    Some(p) if boost => {
                        e.damage_mult *= 1.0 + p * bonus;
                        used_prob = true;
                        rough_prob |= lasting;
                        applied.push(key);
                    }
                    Some(_) if chance => unhandled.push(key.to_owned()),
                    _ => {
                        e.damage_mult *= 1.0 + bonus;
                        applied.push(key);
                    }
                }
            }
            "def_penetrate" | "def_penetrate_fixed" | "magic_resist_penetrate" | "magic_resist_penetrate_fixed" => {
                let (v, rough) = by_chance(v);
                let v = v * stacks;
                used_prob |= rough;
                rough_prob |= rough;
                used_stacks = true;
                match key {
                    "def_penetrate" => e.def_ignore_pct += v,
                    "def_penetrate_fixed" => e.def_ignore_flat += v,
                    "magic_resist_penetrate" => e.res_ignore_pct += v,
                    _ => e.res_ignore_flat += v,
                }
                applied.push(key);
            }
            "def" | "magic_resistance" if v < 0.0 && at_enemies && (if key == "def" { says_def } else { says_res }) => {
                // Lowering the target's DEF or RES works like ignoring it.
                // Values under 1 are percentages ("DEF -10%"), others flat ("RES -15").
                let (amount, rough) = by_chance(-v);
                let amount = amount * stacks;
                used_prob |= rough;
                rough_prob |= rough;
                used_stacks = true;
                match (key, -v < 1.0) {
                    ("def", true) => e.def_ignore_pct += amount,
                    ("def", false) => e.def_ignore_flat += amount,
                    (_, true) => e.res_ignore_pct += amount,
                    (_, false) => e.res_ignore_flat += amount,
                }
                applied.push(key);
            }
            // The operator's own DEF and RES don't change damage dealt.
            "def" | "magic_resistance" => {}
            "prob" | "prob1" | "max_stack_cnt" => {}
            // Other chances ("increases to 50% when ...") are checked below.
            k if k.starts_with("prob") => {}
            // A weight threshold: "enemies with weight 3 or more".
            "value" if lower.contains("weight") => {}
            k if is_ignored_key(k) || TALENT_IGNORED_KEYS.contains(&k) || is_bookkeeping_key(k) => {}
            k => unhandled.push(k.to_owned()),
        }
    }
    if used_prob {
        // "The chance increases to 30% when the skill is active."
        let other_chances = params.iter().filter(|(k, _)| k.starts_with("prob") && !matches!(*k, "prob" | "prob1"));
        unhandled.extend(other_chances.map(|(k, _)| k.to_string()));
    }
    if rough_prob {
        unhandled.push("prob".to_owned());
    }
    if stacks > 1.0 && !used_stacks {
        unhandled.push("max_stack_cnt".to_owned());
    }
    // "Each attack randomly triggers one of the following": which effect
    // applies isn't known, so none is counted.
    if text::is_random_effect(description) && !applied.is_empty() {
        unhandled.extend(applied.iter().map(|k| k.to_string()));
        e = Effects::default();
    }
    unhandled.sort();
    unhandled.dedup();
    (e, unhandled)
}

fn attributes(d: &raw::AttributeData) -> Attributes {
    Attributes {
        max_hp: d.max_hp,
        atk: d.atk,
        def: d.def,
        res: d.magic_resistance,
        base_attack_time: d.base_attack_time,
        attack_speed: d.attack_speed,
    }
}

fn phase_stats(p: &raw::Phase, trust_bonus: Attributes) -> PhaseStats {
    let frames = &p.attributes_key_frames;
    let min = frames.iter().min_by_key(|f| f.level).map(|f| attributes(&f.data)).unwrap_or_default();
    let max = frames.iter().max_by_key(|f| f.level).map(|f| attributes(&f.data)).unwrap_or(min);
    PhaseStats { max_level: p.max_level, min, max, trust_bonus }
}

fn potential_bonus(rank: &raw::PotentialRank) -> Attributes {
    let mut out = Attributes::default();
    let modifiers = rank.buff.as_ref().and_then(|b| b.attributes.as_ref()).map(|a| a.attribute_modifiers.as_slice());
    for m in modifiers.unwrap_or_default() {
        if m.formula_item != "ADDITION" {
            continue;
        }
        match m.attribute_type.as_str() {
            "ATK" => out.atk += m.value,
            "MAX_HP" => out.max_hp += m.value,
            "DEF" => out.def += m.value,
            "MAGIC_RESISTANCE" => out.res += m.value,
            "ATTACK_SPEED" => out.attack_speed += m.value,
            "BASE_ATTACK_TIME" => out.base_attack_time += m.value,
            _ => {} // DP cost, redeploy time: no effect on damage
        }
    }
    out
}

fn convert_skill(cs: &raw::CharSkill, tables: &Tables) -> Option<SkillData> {
    let id = cs.skill_id.as_ref()?;
    let skill = tables.skills.get(id)?;
    let last = skill.levels.last()?;
    Some(SkillData {
        id: id.clone(),
        name: last.name.clone(),
        unlock_elite: parse_phase(&cs.unlock_cond.phase),
        description: strip_tags(last.description.as_deref().unwrap_or("")),
        levels: skill
            .levels
            .iter()
            .map(|l| {
                let mut level = convert_level(l);
                if let Some(fix) = fixes::fix_for(id) {
                    fix.apply(&mut level, &l.blackboard);
                }
                level
            })
            .collect(),
    })
}

fn convert_level(l: &raw::SkillLevel) -> SkillLevel {
    let is_ammo = l.duration_type == "AMMO";
    let template = text::normalize(l.description.as_deref().unwrap_or(""));
    let mut e = Effects::default();
    let mut unhandled = Vec::new();
    let mut ammo = None;
    let mut damaging = false;

    for b in l.blackboard.iter() {
        let key = b.key.strip_prefix("attack@").unwrap_or(&b.key);
        let v = b.value;
        match key {
            "atk" => {
                e.atk_pct += v;
                damaging = true;
            }
            "atk_scale" => {
                e.atk_scale *= v;
                damaging = true;
            }
            "times" => {
                e.hits = Some(v);
                damaging = true;
            }
            "attack_speed" => e.aspd += v,
            "base_attack_time" => e.interval_delta += v,
            "max_target" => e.max_targets = Some(v),
            "def_penetrate" => e.def_ignore_pct += v,
            "def_penetrate_fixed" => e.def_ignore_flat += v,
            "magic_resist_penetrate" => e.res_ignore_pct += v,
            "magic_resist_penetrate_fixed" => e.res_ignore_flat += v,
            "trigger_time" if is_ammo => ammo = Some(v),
            // Raising your own DEF/RES doesn't change damage dealt. A negative
            // value can be a self-debuff or an enemy debuff, so it's flagged.
            "def" | "magic_resistance" if v >= 0.0 => {}
            // "the damage dealt by every attack is only {damage_scale:0%}";
            // conditional ones ("to enemies below 50% HP") stay flagged.
            "damage_scale" if text::placeholder_is_plain_damage(&template, &b.key) => e.damage_mult *= v,
            k if IGNORED_KEYS.contains(&k) => {}
            // The description says what it is: "Can store {ct} charges",
            // "{prob:0%} Physical Dodge", "{value} DP".
            _ if text::placeholder(&template, &b.key).is_some() => {}
            _ => unhandled.push(b.key.clone()),
        }
    }
    if l.skill_type == "PASSIVE" {
        // When a passive counts is up to its text.
        unhandled.push("passive".to_owned());
    }
    unhandled.sort();
    unhandled.dedup();

    let auto_trigger = l.skill_type == "AUTO";
    let kind = if l.skill_type == "PASSIVE" {
        SkillKind::Passive
    } else if is_ammo {
        SkillKind::Ammo
    } else if l.duration > 0.0 {
        SkillKind::Timed
    } else if !damaging {
        SkillKind::Utility
    } else if auto_trigger {
        SkillKind::Proc
    } else {
        SkillKind::Burst
    };

    // Some skills that start with the placing keep their time in a parameter.
    let duration = match l.blackboard.iter().find(|b| b.key == "duration") {
        Some(b) if kind == SkillKind::Passive && l.duration <= 0.0 => b.value,
        _ => l.duration,
    };

    let sp_recovery = match l.sp_data.sp_type.as_str() {
        "INCREASE_WITH_TIME" => SpRecovery::Time,
        "INCREASE_WHEN_ATTACK" => SpRecovery::Attack,
        "INCREASE_WHEN_TAKEN_DAMAGE" => SpRecovery::Hit,
        _ => SpRecovery::None,
    };

    SkillLevel {
        kind,
        auto_trigger,
        sp_recovery,
        sp_cost: l.sp_data.sp_cost,
        init_sp: l.sp_data.init_sp,
        duration,
        ammo,
        damage_type: damage_type_of(&strip_tags(l.description.as_deref().unwrap_or(""))),
        effects: e,
        extras: Vec::new(),
        on_placing: false,
        no_attack: false,
        trait_in: false,
        unhandled,
    }
}

fn convert_modules(char_id: &str, tables: &Tables) -> Vec<ModuleData> {
    let Some(ue) = &tables.uniequip else { return Vec::new() };
    let Some(ids) = ue.char_equip.get(char_id) else { return Vec::new() };
    ids.iter()
        .filter_map(|id| {
            let equip = ue.equip_dict.get(id)?;
            // The default "original" badge has no battle data and no stats.
            let battle = tables.battle_equip.get(id)?;
            let mut phases: Vec<_> = battle.phases.iter().collect();
            phases.sort_by_key(|p| p.equip_level);
            let type_name = match (&equip.type_name1, &equip.type_name2) {
                (Some(a), Some(b)) => format!("{a}-{b}"),
                (Some(a), None) => a.clone(),
                _ => String::new(),
            };
            Some(ModuleData {
                id: id.clone(),
                name: equip.uni_equip_name.clone(),
                type_name,
                unlock_elite: parse_phase(&equip.unlock_evolve_phase),
                unlock_level: equip.unlock_level,
                levels: phases.iter().map(|p| module_attributes(&p.attribute_blackboard)).collect(),
            })
        })
        .collect()
}

fn module_attributes(board: &[raw::Blackboard]) -> Attributes {
    let mut out = Attributes::default();
    for b in board {
        match b.key.as_str() {
            "atk" => out.atk += b.value,
            "max_hp" => out.max_hp += b.value,
            "def" => out.def += b.value,
            "magic_resistance" => out.res += b.value,
            "attack_speed" => out.attack_speed += b.value,
            _ => {}
        }
    }
    out
}

/// `"TIER_6"` → 6. Older data used 0-based numbers (`5` → 6).
pub(crate) fn parse_rarity(s: &str) -> u8 {
    let n = match s.strip_prefix("TIER_") {
        Some(t) => t.parse().unwrap_or(1),
        None => s.parse::<u8>().map_or(1, |n| n + 1),
    };
    n.clamp(1, 6)
}

/// `"PHASE_2"` → 2, `"2"` → 2.
pub(crate) fn parse_phase(s: &str) -> u8 {
    s.strip_prefix("PHASE_").unwrap_or(s).parse().unwrap_or(0)
}

/// Removes the game's rich-text tags (`<@ba.kw>`, `</>`, `<$ba.stun>`).
pub fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

/// The damage type a description says is dealt, if it names exactly one.
/// "Arts damage taken" doesn't count; that's about defense.
fn damage_type_of(text: &str) -> Option<DamageType> {
    let lower = text.to_lowercase();
    let mut found: Vec<DamageType> = Vec::new();
    for (needle, ty) in [
        ("true damage", DamageType::True),
        ("arts damage", DamageType::Arts),
        ("physical damage", DamageType::Physical),
        ("真实伤害", DamageType::True),
        ("法术伤害", DamageType::Arts),
        ("物理伤害", DamageType::Physical),
    ] {
        let dealt = lower
            .match_indices(needle)
            .any(|(i, _)| !lower[i + needle.len()..].trim_start().starts_with("taken"));
        if dealt && !found.contains(&ty) {
            found.push(ty);
        }
    }
    match found.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(json: &str) -> SkillLevel {
        convert_level(&serde_json::from_str::<raw::SkillLevel>(json).unwrap())
    }

    #[test]
    fn tags_are_stripped() {
        assert_eq!(strip_tags("Deals <@ba.kw>Arts damage</>"), "Deals Arts damage");
    }

    #[test]
    fn damage_type_ignores_damage_taken() {
        assert_eq!(damage_type_of("Deals AOE Arts damage in a long line"), Some(DamageType::Arts));
        assert_eq!(damage_type_of("Reduces Arts damage taken by 30%"), None);
        assert_eq!(damage_type_of("dealing 200% ATK as Physical damage"), Some(DamageType::Physical));
        assert_eq!(damage_type_of("deals Physical damage and Arts damage"), None);
        assert_eq!(damage_type_of("攻击造成法术伤害"), Some(DamageType::Arts));
    }

    #[test]
    fn rarity_and_phase_parse_both_formats() {
        assert_eq!(parse_rarity("TIER_6"), 6);
        assert_eq!(parse_rarity("5"), 6);
        assert_eq!(parse_phase("PHASE_2"), 2);
        assert_eq!(parse_phase("1"), 1);
    }

    #[test]
    fn timed_skill_reads_attack_modifiers() {
        let l = level(
            r#"{"name":"Overloading Mode","skillType":"AUTO","durationType":"NONE","duration":15,
                "spData":{"spType":"INCREASE_WITH_TIME","spCost":30,"initSp":20},
                "blackboard":[{"key":"attack@atk_scale","value":1.1},{"key":"attack@times","value":5},
                              {"key":"base_attack_time","value":-0.11}]}"#,
        );
        assert_eq!(l.kind, SkillKind::Timed);
        assert!(l.auto_trigger);
        assert_eq!(l.sp_recovery, SpRecovery::Time);
        assert_eq!(l.effects.atk_scale, 1.1);
        assert_eq!(l.effects.hits, Some(5.0));
        assert_eq!(l.effects.interval_delta, -0.11);
        assert!(l.is_exact());
    }

    #[test]
    fn instant_skills_split_into_proc_burst_and_utility() {
        let proc_ = level(
            r#"{"name":"Power Strike","skillType":"AUTO","durationType":"NONE","duration":0,
                "spData":{"spType":"INCREASE_WHEN_ATTACK","spCost":4},"blackboard":[{"key":"atk_scale","value":1.9}]}"#,
        );
        assert_eq!(proc_.kind, SkillKind::Proc);
        let burst = level(
            r#"{"name":"Slash","skillType":"MANUAL","durationType":"NONE","duration":-1,
                "spData":{"spType":"INCREASE_WITH_TIME","spCost":25},
                "blackboard":[{"key":"atk_scale","value":2},{"key":"times","value":8},{"key":"def_penetrate","value":0.5}]}"#,
        );
        assert_eq!(burst.kind, SkillKind::Burst);
        assert_eq!(burst.effects.def_ignore_pct, 0.5);
        let heal = level(
            r#"{"name":"Regeneration","skillType":"MANUAL","durationType":"NONE","duration":0,
                "spData":{"spType":"INCREASE_WITH_TIME","spCost":20},"blackboard":[{"key":"heal_scale","value":0.4}]}"#,
        );
        assert_eq!(heal.kind, SkillKind::Utility);
    }

    #[test]
    fn ammo_passive_and_quirky_rows() {
        let ammo = level(
            r#"{"name":"Recon","skillType":"MANUAL","durationType":"AMMO","duration":0,
                "spData":{"spType":"INCREASE_WITH_TIME","spCost":45},
                "blackboard":[{"key":"atk","value":0.3},{"key":"attack@trigger_time","value":100}]}"#,
        );
        assert_eq!(ammo.kind, SkillKind::Ammo);
        assert_eq!(ammo.ammo, Some(100.0));
        assert!(ammo.unhandled.is_empty());

        let passive = level(
            r#"{"name":"Passive","skillType":"PASSIVE","durationType":"NONE","duration":-1,
                "spData":{"spType":8,"spCost":0},"blackboard":{}}"#,
        );
        assert_eq!(passive.kind, SkillKind::Passive);
        assert_eq!(passive.sp_recovery, SpRecovery::None);
        assert!(!passive.is_exact());
    }

    #[test]
    fn unknown_and_ambiguous_keys_are_flagged() {
        let l = level(
            r#"{"name":"Burn","skillType":"MANUAL","durationType":"NONE","duration":20,
                "spData":{"spType":"INCREASE_WITH_TIME","spCost":28},
                "blackboard":[{"key":"atk_scale","value":1.4},{"key":"magic_resistance","value":-20},
                              {"key":"interval","value":1},{"key":"def","value":0.5},{"key":"max_hp","value":0.2}]}"#,
        );
        assert_eq!(l.unhandled, vec!["interval".to_string(), "magic_resistance".to_string()]);
        assert!(!l.is_exact());
    }
}
