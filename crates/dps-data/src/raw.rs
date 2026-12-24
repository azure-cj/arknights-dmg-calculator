//! Serde models for the parts of the game's `excel` tables this crate reads.
//!
//! Field names follow the JSON. Unknown fields are ignored, so the models
//! survive new fields being added. The tables have a few quirks, handled here:
//! empty lists can be `[]`, `{}` or `null`, and some enums are strings in most
//! rows but numbers in others (e.g. `"spType": 8` on passive skills).

use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use std::ops::Deref;

use serde::de::{self, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

/// A list that may be written as `[...]`, `{}` or `null`.
#[derive(Clone, Debug, PartialEq)]
pub struct List<T>(pub Vec<T>);

impl<T> Default for List<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Deref for List<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for List<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for V<T> {
            type Value = List<T>;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a list, an empty object or null")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<List<T>, A::Error> {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    out.push(item);
                }
                Ok(List(out))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<List<T>, A::Error> {
                if map.next_key::<IgnoredAny>()?.is_some() {
                    return Err(de::Error::custom("expected a list, found a non-empty object"));
                }
                Ok(List::default())
            }

            fn visit_unit<E>(self) -> Result<List<T>, E> {
                Ok(List::default())
            }

            fn visit_none<E>(self) -> Result<List<T>, E> {
                Ok(List::default())
            }
        }

        d.deserialize_any(V(PhantomData))
    }
}

/// Accepts `"TEXT"` or a number and returns it as a string.
fn text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum T {
        S(String),
        I(i64),
        F(f64),
    }
    Ok(match T::deserialize(d)? {
        T::S(s) => s,
        T::I(i) => i.to_string(),
        T::F(f) => f.to_string(),
    })
}

fn opt_text<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    struct Wrap(#[serde(deserialize_with = "text")] String);
    Ok(Option::<Wrap>::deserialize(d)?.map(|w| w.0))
}

// ---- character_table.json -------------------------------------------------

pub type CharacterTable = HashMap<String, Character>;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Character {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(deserialize_with = "text")]
    pub rarity: String,
    #[serde(deserialize_with = "text")]
    pub profession: String,
    #[serde(default, deserialize_with = "opt_text")]
    pub sub_profession_id: Option<String>,
    #[serde(default)]
    pub is_not_obtainable: bool,
    /// `MELEE` or `RANGED`.
    #[serde(default, deserialize_with = "opt_text")]
    pub position: Option<String>,
    /// Where the operator belongs: a nation, a group in it, a team.
    #[serde(default, deserialize_with = "opt_text")]
    pub nation_id: Option<String>,
    #[serde(default, deserialize_with = "opt_text")]
    pub group_id: Option<String>,
    #[serde(default, deserialize_with = "opt_text")]
    pub team_id: Option<String>,
    /// The class trait, with its numbers.
    #[serde(default, rename = "trait")]
    pub class_trait: Option<Talent>,
    #[serde(default)]
    pub phases: List<Phase>,
    #[serde(default)]
    pub skills: List<CharSkill>,
    #[serde(default)]
    pub potential_ranks: List<PotentialRank>,
    #[serde(default)]
    pub favor_key_frames: List<KeyFrame>,
    #[serde(default)]
    pub talents: List<Talent>,
}

/// One talent slot. Each candidate is a version of the talent that unlocks at
/// some promotion, level and potential.
#[derive(Clone, Debug, Deserialize)]
pub struct Talent {
    #[serde(default)]
    pub candidates: List<TalentCandidate>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TalentCandidate {
    pub unlock_condition: UnlockCond,
    /// 0-based: 0 is potential 1.
    #[serde(default)]
    pub required_potential_rank: u8,
    #[serde(default)]
    pub name: Option<String>,
    /// Already filled in with this candidate's numbers.
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub blackboard: List<Blackboard>,
    /// Hidden talents are game mechanics with no name or text.
    #[serde(default)]
    pub is_hide_talent: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Phase {
    pub max_level: u32,
    #[serde(default)]
    pub attributes_key_frames: List<KeyFrame>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct KeyFrame {
    pub level: u32,
    pub data: AttributeData,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AttributeData {
    pub max_hp: f64,
    pub atk: f64,
    pub def: f64,
    pub magic_resistance: f64,
    pub attack_speed: f64,
    pub base_attack_time: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharSkill {
    #[serde(default)]
    pub skill_id: Option<String>,
    pub unlock_cond: UnlockCond,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UnlockCond {
    #[serde(deserialize_with = "text")]
    pub phase: String,
    #[serde(default)]
    pub level: u32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PotentialRank {
    #[serde(rename = "type", deserialize_with = "text")]
    pub kind: String,
    #[serde(default)]
    pub buff: Option<PotentialBuff>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PotentialBuff {
    #[serde(default)]
    pub attributes: Option<BuffAttributes>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuffAttributes {
    #[serde(default)]
    pub attribute_modifiers: List<AttributeModifier>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttributeModifier {
    #[serde(deserialize_with = "text")]
    pub attribute_type: String,
    #[serde(deserialize_with = "text")]
    pub formula_item: String,
    pub value: f64,
}

// ---- skill_table.json -----------------------------------------------------

pub type SkillTable = HashMap<String, Skill>;

#[derive(Clone, Debug, Deserialize)]
pub struct Skill {
    #[serde(default)]
    pub levels: List<SkillLevel>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillLevel {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(deserialize_with = "text")]
    pub skill_type: String,
    #[serde(deserialize_with = "text")]
    pub duration_type: String,
    pub sp_data: SpData,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub blackboard: List<Blackboard>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpData {
    #[serde(deserialize_with = "text")]
    pub sp_type: String,
    #[serde(default)]
    pub sp_cost: f64,
    #[serde(default)]
    pub init_sp: f64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Blackboard {
    pub key: String,
    #[serde(default)]
    pub value: f64,
}

// ---- uniequip_table.json / battle_equip_table.json -------------------------

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniequipTable {
    pub equip_dict: HashMap<String, Equip>,
    pub char_equip: HashMap<String, List<String>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Equip {
    pub uni_equip_name: String,
    #[serde(default, rename = "typeName1", deserialize_with = "opt_text")]
    pub type_name1: Option<String>,
    #[serde(default, rename = "typeName2", deserialize_with = "opt_text")]
    pub type_name2: Option<String>,
    #[serde(deserialize_with = "text")]
    pub unlock_evolve_phase: String,
    #[serde(default)]
    pub unlock_level: u32,
}

pub type BattleEquipTable = HashMap<String, BattleEquip>;

#[derive(Clone, Debug, Deserialize)]
pub struct BattleEquip {
    #[serde(default)]
    pub phases: List<EquipPhase>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EquipPhase {
    pub equip_level: u32,
    #[serde(default)]
    pub attribute_blackboard: List<Blackboard>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Holder {
        #[serde(default)]
        items: List<u32>,
    }

    fn items(json: &str) -> Vec<u32> {
        serde_json::from_str::<Holder>(json).unwrap().items.0
    }

    #[test]
    fn list_accepts_every_empty_spelling() {
        assert_eq!(items(r#"{"items":[1,2]}"#), vec![1, 2]);
        assert!(items(r#"{"items":[]}"#).is_empty());
        assert!(items(r#"{"items":{}}"#).is_empty());
        assert!(items(r#"{"items":null}"#).is_empty());
        assert!(items(r#"{}"#).is_empty());
    }

    #[test]
    fn list_rejects_non_empty_object() {
        assert!(serde_json::from_str::<Holder>(r#"{"items":{"a":1}}"#).is_err());
    }

    #[test]
    fn text_accepts_strings_and_numbers() {
        let sp: SpData = serde_json::from_str(r#"{"spType":8,"spCost":0,"initSp":0}"#).unwrap();
        assert_eq!(sp.sp_type, "8");
        let sp: SpData = serde_json::from_str(r#"{"spType":"INCREASE_WITH_TIME","spCost":30}"#).unwrap();
        assert_eq!(sp.sp_type, "INCREASE_WITH_TIME");
    }
}
