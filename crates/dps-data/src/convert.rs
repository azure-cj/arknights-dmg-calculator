//! Raw game tables → [`GameData`].

use std::fmt;
use std::path::{Path, PathBuf};

use dps_core::{Attributes, DamageType, PhaseStats};
use serde::de::DeserializeOwned;

use crate::model::{GameData, ModuleData, OperatorData, SkillData, SkillEffects, SkillKind, SkillLevel, SpRecovery};
use crate::raw;

pub const CHARACTER_TABLE: &str = "character_table.json";
pub const SKILL_TABLE: &str = "skill_table.json";
pub const UNIEQUIP_TABLE: &str = "uniequip_table.json";
pub const BATTLE_EQUIP_TABLE: &str = "battle_equip_table.json";
/// Every table the importer reads, as found under `gamedata/excel/`.
pub const TABLES: [&str; 4] = [CHARACTER_TABLE, SKILL_TABLE, UNIEQUIP_TABLE, BATTLE_EQUIP_TABLE];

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

/// The raw tables for one server.
#[derive(Clone, Debug)]
pub struct Tables {
    pub characters: raw::CharacterTable,
    pub skills: raw::SkillTable,
    /// Module tables are optional; without them operators have no modules.
    pub uniequip: Option<raw::UniequipTable>,
    pub battle_equip: raw::BattleEquipTable,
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
        })
    }
}

/// Loads a bundle written by `akdata export`.
pub fn load_bundle(path: &Path) -> Result<GameData, LoadError> {
    read_json(path)
}

/// Converts every playable operator, sorted by name. Tokens, traps,
/// summons and unobtainable entries are skipped.
pub fn convert(server: &str, tables: &Tables) -> GameData {
    let mut operators: Vec<OperatorData> = tables
        .characters
        .iter()
        .filter(|(id, c)| is_playable(id, c))
        .map(|(id, c)| convert_operator(id, c, tables))
        .collect();
    operators.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    GameData { server: server.to_owned(), operators }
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
    let deals_damage = !(c.profession == "MEDIC" && damage_type == DamageType::Physical)
        && !description.to_lowercase().contains("does not attack")
        && !description.contains("不攻击");
    let trust_bonus = c
        .favor_key_frames
        .iter()
        .max_by_key(|f| f.level)
        .map(|f| attributes(&f.data))
        .unwrap_or_default();

    OperatorData {
        id: id.to_owned(),
        name: c.name.clone(),
        rarity: parse_rarity(&c.rarity),
        profession: c.profession.clone(),
        sub_profession: c.sub_profession_id.clone().unwrap_or_default(),
        damage_type,
        deals_damage,
        phases: c.phases.iter().map(|p| phase_stats(p, trust_bonus)).collect(),
        potentials: c.potential_ranks.iter().map(potential_bonus).collect(),
        skills: c.skills.iter().filter_map(|s| convert_skill(s, tables)).collect(),
        modules: convert_modules(id, tables),
    }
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
        levels: skill.levels.iter().map(convert_level).collect(),
    })
}

fn convert_level(l: &raw::SkillLevel) -> SkillLevel {
    let is_ammo = l.duration_type == "AMMO";
    let mut e = SkillEffects::default();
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
            k if IGNORED_KEYS.contains(&k) => {}
            _ => unhandled.push(b.key.clone()),
        }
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
        duration: l.duration,
        ammo,
        damage_type: damage_type_of(&strip_tags(l.description.as_deref().unwrap_or(""))),
        effects: e,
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
fn parse_rarity(s: &str) -> u8 {
    let n = match s.strip_prefix("TIER_") {
        Some(t) => t.parse().unwrap_or(1),
        None => s.parse::<u8>().map_or(1, |n| n + 1),
    };
    n.clamp(1, 6)
}

/// `"PHASE_2"` → 2, `"2"` → 2.
fn parse_phase(s: &str) -> u8 {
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
