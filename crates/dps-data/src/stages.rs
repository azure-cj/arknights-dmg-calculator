//! Stages and their enemies: what the player can pick to count damage against.
//!
//! The bundle holds every stage's code and name, and every enemy's HP, DEF
//! and RES. Which enemies a stage has is in a file of its own per stage (about
//! 50 KB), fetched when the stage is picked: see [`level_url`] and
//! [`GameData::stage_enemies`]. That file can also give an enemy other stats
//! than usual, and says what Challenge Mode changes: DEF +20%, say, or a
//! stronger enemy in place of another.
//!
//! A boss whose DEF or RES changes when it takes another form has the numbers
//! of each: see [`EnemyForm`]. Anything else an enemy does to its own stats
//! during the fight isn't in them.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Deserializer, Serialize};

use crate::forms::{self, EnemyForm, Talents};
use crate::model::GameData;
use crate::raw::List;

/// Where the stage file of `level` (a [`Stage::level`]) can be downloaded from.
pub fn level_url(server: &str, level: &str) -> String {
    format!("https://raw.githubusercontent.com/ArknightsAssets/ArknightsGamedata/master/{server}/gamedata/levels/{level}.json")
}

/// Which rules of a stage file count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    Normal,
    /// A harder stage of its own, not a mode of another. The file can have its
    /// rules under either name, the normal one or Challenge Mode's.
    Hard,
    /// Challenge Mode.
    Challenge,
    SixStar,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    pub id: String,
    /// What the game calls it on the map: `7-18`.
    pub code: String,
    pub name: String,
    /// The episode or part of the event it's in, if that has a name.
    pub area: String,
    /// Sets it apart from others with the same code: `Challenge Mode`.
    pub mode: String,
    pub difficulty: Difficulty,
    /// Its stage file, without the folder all are in or the ending.
    pub level: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnemyRank {
    Normal,
    Elite,
    Boss,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EnemyStats {
    pub hp: f64,
    pub def: f64,
    pub res: f64,
}

/// An enemy as the game's own list has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnemyData {
    pub id: String,
    pub name: String,
    pub rank: EnemyRank,
    /// The versions stages refer to by number, from 0.
    pub levels: Vec<EnemyStats>,
    /// What each version's forms are worked out from. Empty for enemies that
    /// have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) talents: Vec<Talents>,
}

/// An enemy as it is in one stage.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StageEnemy {
    pub id: String,
    pub name: String,
    pub rank: EnemyRank,
    #[serde(flatten)]
    pub stats: EnemyStats,
    /// If its DEF or RES changes with its form, what they are in each, in the
    /// order they come.
    pub forms: Vec<EnemyForm>,
}

/// Letters and digits only, in lower case: how names and codes are compared.
fn plain(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

impl GameData {
    /// Stages by code or name, the best match first: the code itself, codes
    /// that begin with it, then names and areas with it in them.
    pub fn find_stages(&self, query: &str) -> Vec<&Stage> {
        let (typed, wanted) = (query.trim().to_lowercase(), plain(query));
        if wanted.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u8, &Stage)> = self
            .stages
            .iter()
            .filter_map(|stage| {
                let code = stage.code.to_lowercase();
                let how = if code == typed {
                    0
                } else if plain(&code) == wanted {
                    1
                } else if code.starts_with(&typed) {
                    2
                } else if plain(&stage.name).contains(&wanted) {
                    3
                } else if plain(&stage.area).contains(&wanted) {
                    4
                } else {
                    return None;
                };
                Some((how, stage))
            })
            .collect();
        found.sort_by_key(|(how, _)| *how);
        found.into_iter().map(|(_, stage)| stage).collect()
    }

    /// Enemies by name, with their usual stats, bosses first. Ones that look
    /// the same to the player are listed once.
    pub fn find_enemies(&self, query: &str) -> Vec<StageEnemy> {
        let wanted = plain(query);
        if wanted.is_empty() {
            return Vec::new();
        }
        let found = self.enemies.iter().filter(|enemy| plain(&enemy.name).contains(&wanted)).flat_map(|enemy| {
            enemy.levels.iter().enumerate().map(|(level, &stats)| StageEnemy {
                id: enemy.id.clone(),
                name: enemy.name.clone(),
                rank: enemy.rank,
                stats,
                forms: enemy.talents.get(level).map(|own| forms::forms(&enemy.id, stats, own)).unwrap_or_default(),
            })
        });
        let mut found = without_twins(found);
        found.sort_by_key(|enemy| (std::cmp::Reverse(enemy.rank), plain(&enemy.name) != wanted));
        found
    }

    /// The enemies of `stage`, bosses first, from its stage file. They have
    /// the stats they have there, in the stage's own mode.
    pub fn stage_enemies(&self, stage: &Stage, file: &[u8]) -> Result<Vec<StageEnemy>, serde_json::Error> {
        let level: Level = serde_json::from_slice(file)?;
        let known: HashMap<&str, &EnemyData> = self.enemies.iter().map(|enemy| (enemy.id.as_str(), enemy)).collect();
        let (on, off): (Vec<&Rune>, Vec<&Rune>) =
            level.runes.iter().partition(|rune| rune.difficulty_mask.includes(stage.difficulty));

        let swaps = |runes: &[&Rune]| -> HashMap<String, String> {
            let swaps = runes.iter().filter(|rune| rune.key == "level_enemy_replace");
            swaps.filter_map(|rune| Some((rune.text("key")?.to_owned(), rune.text("value")?.to_owned()))).collect()
        };
        let (swapped, other_modes) = (swaps(&on), swaps(&off));
        let groups = |runes: &[&Rune], key: &str| -> HashSet<String> {
            let runes = runes.iter().filter(|rune| rune.key == key);
            runes.filter_map(|rune| rune.text("key")).flat_map(|names| names.split('|')).map(str::to_owned).collect()
        };
        let shown = groups(&on, "level_hidden_group_enable");
        let mut hidden = groups(&off, "level_hidden_group_enable");
        hidden.retain(|group| !shown.contains(group));
        hidden.extend(groups(&on, "level_hidden_group_disable"));
        // In the main story a group no rule names is a leftover: the file of
        // the other environment has the rule. In events, something that
        // happens in the battle can call it in, and so can the options of a
        // six-star stage.
        let known_group = |group: &String| shown.contains(group) || groups(&off, "level_hidden_group_disable").contains(group);
        let leftover = |group: &String| {
            stage.level.starts_with("obt/main/") && stage.difficulty != Difficulty::SixStar && !known_group(group)
        };

        // Who comes, and who would only come in another mode.
        let (mut comes, mut elsewhere) = (HashSet::new(), HashSet::new());
        for action in level.actions() {
            let id = swapped.get(&action.key).unwrap_or(&action.key).clone();
            match &action.hidden_group {
                Some(group) if hidden.contains(group) || leftover(group) => elsewhere.insert(id),
                _ => comes.insert(id),
            };
        }
        elsewhere.extend(other_modes.into_values());
        // One that was swapped for another doesn't come itself.
        elsewhere.extend(swapped.keys().filter(|id| !swapped.values().any(|new| new == *id)).cloned());

        let enemies = level.enemy_db_refs.iter().filter(|one| comes.contains(&one.id) || !elsewhere.contains(&one.id));
        let enemies = enemies.filter_map(|one| {
            let (mut enemy, kind, talents) = one.resolve(&known)?;
            // Part of a scene, not of the fight.
            if !comes.contains(&one.id) && enemy.name.ends_with("for animation") {
                return None;
            }
            for rune in &on {
                rune.change(&one.id, &mut enemy.stats);
            }
            enemy.forms = forms::forms(&kind, enemy.stats, &talents);
            Some((comes.contains(&one.id), enemy))
        });
        // Those that aren't sent in by the stage itself are called in by
        // others, or are parts of a boss: they come last in their rank.
        let mut enemies: Vec<(bool, StageEnemy)> = enemies.collect();
        enemies.sort_by_key(|(comes, enemy)| (std::cmp::Reverse(enemy.rank), !comes));
        Ok(without_twins(enemies.into_iter().map(|(_, enemy)| enemy)))
    }
}

/// Leaves out enemies the player couldn't tell from one before them.
fn without_twins(enemies: impl Iterator<Item = StageEnemy>) -> Vec<StageEnemy> {
    let mut seen = HashSet::new();
    enemies
        .filter(|e| seen.insert((e.name.clone(), e.rank, [e.stats.hp, e.stats.def, e.stats.res].map(f64::to_bits))))
        .collect()
}

// ---- stage_table.json, zone_table.json --------------------------------------

#[derive(Clone, Debug, Deserialize)]
pub struct StageTable {
    stages: Ordered<RawStage>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStage {
    stage_type: String,
    difficulty: String,
    #[serde(default)]
    diff_group: Option<String>,
    level_id: Option<String>,
    zone_id: String,
    code: Option<String>,
    name: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ZoneTable {
    zones: HashMap<String, RawZone>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawZone {
    zone_name_first: Option<String>,
    zone_name_second: Option<String>,
    zone_name_third: Option<String>,
}

/// Every stage that can be fought in, in the game's own order.
pub(crate) fn stages(table: &StageTable, zones: &ZoneTable) -> Vec<Stage> {
    // Which files were used, for what, and by which codes.
    let mut seen: HashMap<(String, Difficulty), Vec<String>> = HashMap::new();
    // Harder versions of some stages have nothing else to tell them apart by.
    let mut versions: HashMap<[String; 3], usize> = HashMap::new();
    let stages = table.stages.0.iter().filter_map(|(id, raw)| {
        let (code, name, level) = (raw.code.clone()?, raw.name.clone()?, raw.level_id.as_ref()?.to_lowercase());
        let group = raw.diff_group.as_deref().unwrap_or("NONE");
        // The files of the easy version of a story stage aren't published.
        if code.is_empty() || level.is_empty() || group == "EASY" || !is_level(&level) {
            return None;
        }
        let difficulty = match raw.difficulty.as_str() {
            "NORMAL" => Difficulty::Normal,
            "FOUR_STAR" => Difficulty::Challenge,
            "SIX_STAR" => Difficulty::SixStar,
            _ => return None,
        };
        // An event's rerun can list its stages a second time.
        let codes = seen.entry((level.clone(), difficulty)).or_default();
        if codes.contains(&code) {
            return None;
        }
        codes.push(code.clone());
        // Co-op events have a harder stage with the file of an easier one.
        let shared = codes.len() > 1;
        let difficulty = match difficulty {
            Difficulty::Normal if shared || group == "TOUGH" => Difficulty::Hard,
            other => other,
        };
        let mode = match (difficulty, group) {
            (Difficulty::Challenge, _) => "Challenge Mode",
            (Difficulty::SixStar, _) => "Adverse Combat",
            (_, "TOUGH") => "Adverse Environment",
            (_, "NORMAL") => "Standard Environment",
            _ => special_mode(id),
        };
        let area = area(&raw.stage_type, zones.zones.get(&raw.zone_id));
        let version = versions.entry([&code, &name, mode].map(str::to_owned)).or_default();
        *version += 1;
        let mode = match (*version, mode) {
            (1, _) => mode.to_owned(),
            (n, "") => format!("Version {n}"),
            (n, _) => format!("{mode}, version {n}"),
        };
        Some(Stage { id: id.clone(), code, name, area, mode, difficulty, level })
    });
    stages.collect()
}

/// What the game calls a harder version that is a stage of its own. Only its
/// id says that it's one.
fn special_mode(id: &str) -> &'static str {
    if id.starts_with("lt_") && id.ends_with("_ex") {
        "Emergency Supply Mode"
    } else if id.contains("bossrush_ex") {
        "Spectacular Trial"
    } else if id.contains("bossrush_fin") {
        "Ultimate Trial"
    } else {
        ""
    }
}

fn area(stage_type: &str, zone: Option<&RawZone>) -> String {
    match stage_type {
        "CAMPAIGN" => return "Annihilation".into(),
        "CLIMB_TOWER" => return "Stationary Security Service".into(),
        _ => {}
    }
    let Some(zone) = zone else { return String::new() };
    // `EPISODE 07` for the main story, in any of its forms.
    if let Some(number) = zone.zone_name_third.as_deref().and_then(|name| name.strip_prefix("EPISODE ")) {
        return match number.trim_start_matches('0') {
            "" => "Prologue".into(),
            number => format!("Episode {number}"),
        };
    }
    zone.zone_name_second.clone().or_else(|| zone.zone_name_first.clone()).unwrap_or_default()
}

/// A path the stage files can have. It ends up in an address and in a file
/// name, so nothing else is let through.
fn is_level(level: &str) -> bool {
    level.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'/'))
}

/// A JSON object's entries in the order they're written.
#[derive(Clone, Debug)]
struct Ordered<T>(Vec<(String, T)>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Ordered<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Entries<T>(std::marker::PhantomData<T>);

        impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Entries<T> {
            type Value = Ordered<T>;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Ordered<T>, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Ordered(entries))
            }
        }

        d.deserialize_map(Entries(std::marker::PhantomData))
    }
}

// ---- enemy_database.json ----------------------------------------------------

/// Enemy id → its versions. A later version only says what differs from the
/// first.
pub type EnemyDatabase = HashMap<String, Vec<RawVersion>>;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawVersion {
    level: usize,
    enemy_data: RawEnemy,
}

/// Something that may be left as it was.
#[derive(Clone, Debug, Deserialize)]
struct Field<T> {
    #[serde(rename = "m_defined")]
    defined: bool,
    #[serde(rename = "m_value")]
    value: Option<T>,
}

impl<T: Clone> Field<T> {
    fn get(field: &Option<Self>) -> Option<T> {
        field.as_ref().filter(|field| field.defined).and_then(|field| field.value.clone())
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawEnemy {
    name: Option<Field<String>>,
    prefab_key: Option<Field<String>>,
    attributes: Option<RawAttributes>,
    level_type: Option<Field<String>>,
    talent_blackboard: Parameters,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawAttributes {
    max_hp: Option<Field<f64>>,
    def: Option<Field<f64>>,
    magic_resistance: Option<Field<f64>>,
}

impl RawEnemy {
    /// These stats, with `before` where it says nothing.
    fn stats(&self, before: EnemyStats) -> EnemyStats {
        let Some(own) = &self.attributes else { return before };
        EnemyStats {
            hp: Field::get(&own.max_hp).unwrap_or(before.hp),
            def: Field::get(&own.def).unwrap_or(before.def),
            res: Field::get(&own.magic_resistance).unwrap_or(before.res),
        }
    }

    /// The talents that the forms of the enemy `id` need, with `before` where
    /// it says nothing.
    fn talents(&self, id: &str, mut before: Talents) -> Talents {
        let own = self.talent_blackboard.numbers().into_iter().filter(|(key, _)| forms::needs(id, key));
        before.extend(own.map(|(key, value)| (key.to_owned(), value)));
        before
    }

    fn rank(&self) -> Option<EnemyRank> {
        match Field::get(&self.level_type)?.as_str() {
            "BOSS" => Some(EnemyRank::Boss),
            "ELITE" => Some(EnemyRank::Elite),
            _ => Some(EnemyRank::Normal),
        }
    }
}

pub(crate) fn enemies(database: &EnemyDatabase) -> Vec<EnemyData> {
    let mut enemies: Vec<EnemyData> = database
        .iter()
        .filter_map(|(id, versions)| {
            let first = &versions.iter().find(|version| version.level == 0)?.enemy_data;
            let usual = first.stats(EnemyStats::default());
            let count = versions.iter().map(|version| version.level + 1).max().unwrap_or(0);
            // A made-up number mustn't ask for a huge list.
            let mut levels = vec![usual; count.min(100)];
            let usually = first.talents(id, Talents::new());
            let mut talents = vec![usually.clone(); levels.len()];
            for version in versions {
                if let Some(stats) = levels.get_mut(version.level) {
                    *stats = version.enemy_data.stats(usual);
                    talents[version.level] = version.enemy_data.talents(id, usually.clone());
                }
            }
            if talents.iter().all(Talents::is_empty) {
                talents.clear();
            }
            Some(EnemyData {
                id: id.clone(),
                name: Field::get(&first.name)?.trim().to_owned(),
                rank: first.rank().unwrap_or(EnemyRank::Normal),
                levels,
                talents,
            })
        })
        .collect();
    enemies.sort_by(|a, b| a.id.cmp(&b.id));
    enemies
}

// ---- a stage file -----------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Level {
    #[serde(default)]
    enemy_db_refs: List<EnemyRef>,
    #[serde(default)]
    runes: List<Rune>,
    #[serde(default)]
    waves: List<Wave>,
    #[serde(default)]
    branches: Option<HashMap<String, Branch>>,
}

#[derive(Deserialize)]
struct Wave {
    #[serde(default)]
    fragments: List<Fragment>,
}

#[derive(Deserialize)]
struct Branch {
    #[serde(default)]
    phases: List<Fragment>,
}

#[derive(Deserialize)]
struct Fragment {
    #[serde(default)]
    actions: List<Action>,
}

/// Something the stage does: sending in enemies, mostly.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Action {
    #[serde(default)]
    key: String,
    #[serde(default)]
    hidden_group: Option<String>,
}

impl Level {
    /// Other kinds of actions have keys that are no enemy's, and do no harm.
    fn actions(&self) -> impl Iterator<Item = &Action> {
        let waves = self.waves.iter().flat_map(|wave| wave.fragments.iter());
        let branches = self.branches.iter().flat_map(HashMap::values).flat_map(|branch| branch.phases.iter());
        waves.chain(branches).flat_map(|fragment| fragment.actions.iter())
    }
}

/// An enemy the stage can have.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnemyRef {
    id: String,
    level: usize,
    /// It's one from the game's list; otherwise the stage says all about it.
    #[serde(default = "yes")]
    use_db: bool,
    #[serde(default)]
    overwritten_data: Option<RawEnemy>,
}

fn yes() -> bool {
    true
}

impl EnemyRef {
    /// The enemy before any rules, which of the game's enemies it is, and that
    /// one's talents as they are here.
    fn resolve(&self, known: &HashMap<&str, &EnemyData>) -> Option<(StageEnemy, String, Talents)> {
        let own = self.overwritten_data.as_ref();
        // One made for the stage alone names the enemy it looks like.
        let looks = own.and_then(|own| Field::get(&own.prefab_key));
        let base = known.get(self.id.as_str()).or_else(|| known.get(looks.as_deref()?));
        let usual = base.map(|base| *base.levels.get(self.level).unwrap_or(&base.levels[0]));
        let name = own.and_then(|own| Field::get(&own.name)).map(|name| name.trim().to_owned());
        let kind = base.map_or(&self.id, |base| &base.id).clone();
        let usually = base.filter(|_| self.use_db).and_then(|base| base.talents.get(self.level).or(base.talents.first()));
        let mut talents = usually.cloned().unwrap_or_default();
        if let Some(own) = own {
            talents = own.talents(&kind, talents);
        }
        let enemy = StageEnemy {
            id: self.id.clone(),
            name: name.or_else(|| base.map(|base| base.name.clone()))?,
            rank: own.and_then(RawEnemy::rank).or(base.map(|base| base.rank)).unwrap_or(EnemyRank::Normal),
            stats: match own {
                Some(own) => own.stats(usual.filter(|_| self.use_db).unwrap_or_default()),
                None => usual?,
            },
            forms: Vec::new(),
        };
        Some((enemy, kind, talents))
    }
}

/// A rule of the stage, for some modes or all.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rune {
    key: String,
    difficulty_mask: Mask,
    #[serde(default)]
    blackboard: Parameters,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Mask {
    Name(String),
    Bits(u32),
}

impl Mask {
    fn includes(&self, difficulty: Difficulty) -> bool {
        let wanted = match difficulty {
            Difficulty::Normal => 1,
            Difficulty::Challenge => 2,
            Difficulty::Hard => 1 | 2,
            Difficulty::SixStar => 8,
        };
        let mask = match self {
            Self::Bits(mask) => *mask,
            Self::Name(name) => match name.as_str() {
                "ALL" => 15,
                "NORMAL" => 1,
                "FOUR_STAR" => 2,
                "SIX_STAR" => 8,
                _ => 0,
            },
        };
        mask & wanted != 0
    }
}

/// Named numbers and texts, written as a list or, in older files, as an
/// object.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(untagged)]
enum Parameters {
    List(Vec<Parameter>),
    Object(HashMap<String, serde_json::Value>),
    #[default]
    Nothing,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Parameter {
    key: String,
    #[serde(default)]
    value: Option<f64>,
    #[serde(default)]
    value_str: Option<String>,
}

impl Parameters {
    fn numbers(&self) -> Vec<(&str, f64)> {
        match self {
            Self::List(list) => list.iter().filter_map(|p| Some((p.key.as_str(), p.value?))).collect(),
            Self::Object(map) => map.iter().filter_map(|(key, value)| Some((key.as_str(), value.as_f64()?))).collect(),
            Self::Nothing => Vec::new(),
        }
    }
}

impl Rune {
    fn number(&self, key: &str) -> Option<f64> {
        match &self.blackboard {
            Parameters::List(list) => list.iter().find(|p| p.key == key)?.value,
            Parameters::Object(map) => map.get(key)?.as_f64(),
            Parameters::Nothing => None,
        }
    }

    fn text(&self, key: &str) -> Option<&str> {
        match &self.blackboard {
            Parameters::List(list) => list.iter().find(|p| p.key == key)?.value_str.as_deref(),
            Parameters::Object(map) => map.get(key)?.as_str(),
            Parameters::Nothing => None,
        }
    }

    /// Applies the rule to the enemy `id`, if it's one about enemies' stats.
    fn change(&self, id: &str, stats: &mut EnemyStats) {
        let by: fn(f64, f64) -> f64 = match self.key.as_str() {
            "enemy_attribute_mul" | "ebuff_attribute" => |stat, by| stat * by,
            "enemy_attribute_add" => |stat, by| stat + by,
            _ => return,
        };
        // `enemy_1007_slime#1` is a slime made for this stage.
        let named = |list: &str| list.split('|').any(|one| one == id || one == "any" || Some(one) == id.split('#').next());
        if self.text("enemy").is_some_and(|only| !named(only)) || self.text("enemy_exclude").is_some_and(named) {
            return;
        }
        for (key, stat) in [("max_hp", &mut stats.hp), ("def", &mut stats.def), ("magic_resistance", &mut stats.res)] {
            if let Some(value) = self.number(key) {
                // 800 × 1.1 comes out a hair over 880.
                *stat = (by(*stat, value).max(0.0) * 1000.0).round() / 1000.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enemy(id: &str, name: &str, rank: EnemyRank, stats: &[(f64, f64, f64)]) -> EnemyData {
        let levels = stats.iter().map(|&(hp, def, res)| EnemyStats { hp, def, res }).collect();
        EnemyData { id: id.into(), name: name.into(), rank, levels, talents: Vec::new() }
    }

    fn stage(code: &str, name: &str, difficulty: Difficulty) -> Stage {
        Stage {
            id: format!("{code} {difficulty:?}"),
            code: code.into(),
            name: name.into(),
            area: "Episode 7".into(),
            mode: String::new(),
            difficulty,
            level: "obt/main/level".into(),
        }
    }

    fn data() -> GameData {
        GameData {
            format: 0,
            server: "en".into(),
            operators: Vec::new(),
            stages: vec![
                stage("17-1", "Elsewhere", Difficulty::Normal),
                stage("7-18", "Death of a Patriot", Difficulty::Normal),
                stage("7-18", "Death of a Patriot", Difficulty::Challenge),
                stage("7-1", "Beginning", Difficulty::Normal),
            ],
            enemies: vec![
                enemy("slime", "Slug", EnemyRank::Normal, &[(500.0, 100.0, 0.0), (900.0, 200.0, 0.0)]),
                enemy("slime_2", "Slug Alpha", EnemyRank::Elite, &[(800.0, 300.0, 20.0)]),
                enemy("boss", "Patriot", EnemyRank::Boss, &[(45000.0, 500.0, 45.0)]),
            ],
        }
    }

    fn list(enemies: Vec<StageEnemy>) -> Vec<(String, f64, f64)> {
        enemies.into_iter().map(|e| (e.name, e.stats.def, e.stats.res)).collect()
    }

    fn named(rows: &[(&str, f64, f64)]) -> Vec<(String, f64, f64)> {
        rows.iter().map(|&(name, def, res)| (name.to_owned(), def, res)).collect()
    }

    const FILE: &str = r#"{
        "enemyDbRefs": [
            {"useDb": true, "id": "slime", "level": 1, "overwrittenData": null},
            {"useDb": true, "id": "slime_2", "level": 0},
            {"useDb": true, "id": "boss", "level": 0, "overwrittenData": {"attributes": {
                "def": {"m_defined": true, "m_value": 600}, "magicResistance": {"m_defined": false, "m_value": 0}}}},
            {"useDb": false, "id": "slime#1", "level": 0, "overwrittenData": {
                "name": {"m_defined": true, "m_value": "Odd Slug"}, "prefabKey": {"m_defined": true, "m_value": "slime"},
                "attributes": {"maxHp": {"m_defined": true, "m_value": 1}, "def": {"m_defined": true, "m_value": 10}}}}
        ],
        "runes": [
            {"key": "level_enemy_replace", "difficultyMask": "FOUR_STAR", "blackboard": [
                {"key": "key", "value": 0, "valueStr": "slime"}, {"key": "value", "value": 0, "valueStr": "slime_2"}]},
            {"key": "enemy_attribute_mul", "difficultyMask": "FOUR_STAR", "blackboard": {"def": 1.5}},
            {"key": "enemy_attribute_add", "difficultyMask": 2, "blackboard": [
                {"key": "enemy", "value": 0, "valueStr": "x|boss"}, {"key": "magic_resistance", "value": 10, "valueStr": null}]},
            {"key": "enemy_attribute_mul", "difficultyMask": "FOUR_STAR", "blackboard": [
                {"key": "enemy_exclude", "value": 0, "valueStr": "boss|slime_2"}, {"key": "def", "value": 2}]},
            {"key": "char_attribute_mul", "difficultyMask": "ALL", "blackboard": [{"key": "def", "value": 9}]}
        ],
        "waves": [{"fragments": [{"actions": [
            {"actionType": "STORY", "key": "a story"}, {"actionType": "SPAWN", "key": "slime", "hiddenGroup": null},
            {"actionType": "SPAWN", "key": "boss"}]}]}],
        "branches": {"b": {"phases": [{"actions": {}}, {"actions": [{"actionType": "SPAWN", "key": "slime#1"}]}]}}
    }"#;

    #[test]
    fn a_stage_has_its_own_version_of_each_enemy() {
        let d = data();
        let found = d.stage_enemies(&d.stages[1], FILE.as_bytes()).unwrap();
        assert_eq!(list(found), named(&[("Patriot", 600.0, 45.0), ("Slug", 200.0, 0.0), ("Odd Slug", 10.0, 0.0)]));
    }

    #[test]
    fn challenge_mode_swaps_and_strengthens_them() {
        let d = data();
        let found = d.stage_enemies(&d.stages[2], FILE.as_bytes()).unwrap();
        assert_eq!(list(found), named(&[("Patriot", 900.0, 55.0), ("Slug Alpha", 450.0, 20.0), ("Odd Slug", 30.0, 0.0)]));
    }

    #[test]
    fn enemies_of_another_mode_are_left_out() {
        let d = data();
        let file = r#"{"enemyDbRefs": [{"id": "slime", "level": 0}, {"id": "slime_2", "level": 0}, {"id": "boss", "level": 0}],
            "runes": [{"key": "level_hidden_group_enable", "difficultyMask": "FOUR_STAR",
                "blackboard": [{"key": "key", "value": 0, "valueStr": "hard"}]}],
            "waves": [{"fragments": [{"actions": [{"key": "slime"}, {"key": "slime_2", "hiddenGroup": "hard"}]}]}]}"#;
        // The boss isn't sent in by the stage, but nothing says it's for
        // another mode.
        let normal = d.stage_enemies(&d.stages[1], file.as_bytes()).unwrap();
        assert_eq!(list(normal), named(&[("Patriot", 500.0, 45.0), ("Slug", 100.0, 0.0)]));
        let challenge = d.stage_enemies(&d.stages[2], file.as_bytes()).unwrap();
        assert_eq!(challenge.len(), 3);
    }

    #[test]
    fn a_harder_stage_takes_the_rules_of_both_names() {
        let mut d = data();
        d.stages[1].difficulty = Difficulty::Hard;
        let file = r#"{"enemyDbRefs": [{"id": "boss", "level": 0}], "runes": [
            {"key": "enemy_attribute_mul", "difficultyMask": "FOUR_STAR", "blackboard": {"def": 1.1}},
            {"key": "enemy_attribute_add", "difficultyMask": "NORMAL", "blackboard": {"magic_resistance": 5}}]}"#;
        let found = d.stage_enemies(&d.stages[1], file.as_bytes()).unwrap();
        // Not 550.0000000000001.
        assert_eq!(list(found), named(&[("Patriot", 550.0, 50.0)]));
    }

    #[test]
    fn a_boss_has_the_stats_of_each_form_in_the_stage() {
        let database: EnemyDatabase = serde_json::from_str(
            r#"{"enemy_1530_white": [
                {"level": 0, "enemyData": {"name": {"m_defined": true, "m_value": "Kreide"},
                    "attributes": {"def": {"m_defined": true, "m_value": 400}, "magicResistance": {"m_defined": true, "m_value": 20}},
                    "talentBlackboard": [{"key": "P1_Passive.def", "value": 800, "valueStr": null}, {"key": "other.def", "value": 9},
                        {"key": "P1_Passive.magic_resistance", "value": 50}]}},
                {"level": 1, "enemyData": {"talentBlackboard": {"P1_Passive.def": 1000, "P1_Passive.how": "x"}}},
                {"level": 2, "enemyData": {"talentBlackboard": null}}],
              "other": [{"level": 0, "enemyData": {"name": {"m_defined": true, "m_value": "Other"}, "talentBlackboard": [{"key": "x.def", "value": 1}]}}]}"#,
        )
        .unwrap();
        let mut d = data();
        d.enemies = enemies(&database);
        assert!(d.enemies.iter().find(|enemy| enemy.id == "other").unwrap().talents.is_empty());
        // The bundle keeps them.
        d = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        let forms = |enemy: &StageEnemy| enemy.forms.iter().map(|form| (form.def, form.res)).collect::<Vec<_>>();
        assert_eq!(forms(&d.find_enemies("kreide")[0]), [(1200.0, 70.0), (400.0, 20.0)]);

        // Rules change the usual stats, not what a form adds.
        let file = r#"{"enemyDbRefs": [{"id": "enemy_1530_white", "level": 1}],
            "runes": [{"key": "enemy_attribute_mul", "difficultyMask": "ALL", "blackboard": {"def": 1.5}}]}"#;
        assert_eq!(forms(&d.stage_enemies(&d.stages[1], file.as_bytes()).unwrap()[0]), [(1600.0, 70.0), (600.0, 20.0)]);

        // One made for the stage, which says all about itself.
        let file = r#"{"enemyDbRefs": [{"useDb": false, "id": "enemy_1530_white_b", "level": 0, "overwrittenData": {
            "prefabKey": {"m_defined": true, "m_value": "enemy_1530_white"},
            "attributes": {"def": {"m_defined": true, "m_value": 100}}, "talentBlackboard": [{"key": "P1_Passive.def", "value": 50}]}}]}"#;
        assert_eq!(forms(&d.stage_enemies(&d.stages[1], file.as_bytes()).unwrap()[0]), [(150.0, 0.0), (100.0, 0.0)]);
    }

    #[test]
    fn a_rule_can_be_for_any_enemy() {
        let d = data();
        let file = r#"{"enemyDbRefs": [{"id": "boss", "level": 0}], "runes": [
            {"key": "enemy_attribute_mul", "difficultyMask": "NORMAL", "blackboard": [
                {"key": "def", "value": 1.2, "valueStr": null}, {"key": "enemy", "value": 0, "valueStr": "any"}]}]}"#;
        assert_eq!(list(d.stage_enemies(&d.stages[1], file.as_bytes()).unwrap()), named(&[("Patriot", 600.0, 45.0)]));
    }

    #[test]
    fn a_group_no_rule_names_counts_in_events_only() {
        let mut d = data();
        let file = r#"{"enemyDbRefs": [{"id": "slime", "level": 0}, {"id": "slime_2", "level": 0}],
            "waves": [{"fragments": [{"actions": [{"key": "slime"}, {"key": "slime_2", "hiddenGroup": "h"}]}]}]}"#;
        assert_eq!(d.stage_enemies(&d.stages[1], file.as_bytes()).unwrap().len(), 1);
        d.stages[1].level = "activities/a/level".into();
        assert_eq!(d.stage_enemies(&d.stages[1], file.as_bytes()).unwrap().len(), 2);
    }

    #[test]
    fn an_enemy_made_for_the_stage_borrows_no_stats() {
        let d = data();
        let file = r#"{"enemyDbRefs": [{"useDb": false, "id": "boss_b", "level": 0, "overwrittenData": {
            "prefabKey": {"m_defined": true, "m_value": "boss"},
            "attributes": {"maxHp": {"m_defined": true, "m_value": 9000}, "def": {"m_defined": false, "m_value": 0}}}}]}"#;
        let found = d.stage_enemies(&d.stages[1], file.as_bytes()).unwrap();
        assert_eq!((found[0].name.as_str(), found[0].rank), ("Patriot", EnemyRank::Boss));
        assert_eq!(found[0].stats, EnemyStats { hp: 9000.0, def: 0.0, res: 0.0 });
    }

    #[test]
    fn a_stage_is_found_by_code_or_name() {
        let d = data();
        let codes = |query: &str| -> Vec<&str> { d.find_stages(query).into_iter().map(|s| s.code.as_str()).collect() };
        assert_eq!(codes("7-1"), ["7-1", "7-18", "7-18"]);
        assert_eq!(codes(" 718 "), ["7-18", "7-18"]);
        assert_eq!(codes("patriot"), ["7-18", "7-18"]);
        assert!(codes(" - ").is_empty());
        assert!(codes("nowhere").is_empty());
    }

    #[test]
    fn an_enemy_is_found_by_name() {
        let d = data();
        assert_eq!(list(d.find_enemies("slug")), named(&[("Slug Alpha", 300.0, 20.0), ("Slug", 100.0, 0.0), ("Slug", 200.0, 0.0)]));
        assert!(d.find_enemies("").is_empty());
    }

    #[test]
    fn a_later_version_keeps_what_it_doesnt_say() {
        let database: EnemyDatabase = serde_json::from_str(
            r#"{"boss": [
                {"level": 0, "enemyData": {"name": {"m_defined": true, "m_value": "Patriot "},
                    "levelType": {"m_defined": true, "m_value": "BOSS"},
                    "attributes": {"maxHp": {"m_defined": true, "m_value": 45000}, "def": {"m_defined": true, "m_value": 500},
                        "magicResistance": {"m_defined": true, "m_value": 45.0}}}},
                {"level": 1, "enemyData": {"name": {"m_defined": false, "m_value": null},
                    "attributes": {"maxHp": {"m_defined": true, "m_value": 60000}, "def": {"m_defined": false, "m_value": 0}}}}]}"#,
        )
        .unwrap();
        assert_eq!(
            enemies(&database),
            [enemy("boss", "Patriot", EnemyRank::Boss, &[(45000.0, 500.0, 45.0), (60000.0, 500.0, 45.0)])]
        );
    }

    #[test]
    fn harder_versions_have_the_games_own_names() {
        assert_eq!(special_mode("lt_08_06_ex"), "Emergency Supply Mode");
        assert_eq!(special_mode("act6bossrush_ex04"), "Spectacular Trial");
        assert_eq!(special_mode("act6bossrush_fin04"), "Ultimate Trial");
        assert_eq!(special_mode("act6bossrush_04"), "");
        assert_eq!(special_mode("act29side_ex08"), "");
    }

    #[test]
    fn stages_without_a_fight_or_a_file_are_left_out() {
        let table: StageTable = serde_json::from_str(
            r#"{"stages": {
                "b": {"stageType": "MAIN", "difficulty": "NORMAL", "diffGroup": "NONE", "levelId": "Obt/Main/level_b", "zoneId": "z", "code": "7-2", "name": "B"},
                "a": {"stageType": "MAIN", "difficulty": "NORMAL", "diffGroup": "NONE", "levelId": "Obt/Main/level_a", "zoneId": "z", "code": "7-1", "name": "A"},
                "a#f#": {"stageType": "MAIN", "difficulty": "FOUR_STAR", "levelId": "Obt/Main/level_a", "zoneId": "z", "code": "7-1", "name": "A"},
                "a_ex": {"stageType": "MAIN", "difficulty": "NORMAL", "levelId": "Obt/Main/level_a_ex", "zoneId": "z", "code": "7-1", "name": "A"},
                "a_again": {"stageType": "MAIN", "difficulty": "NORMAL", "levelId": "Obt/Main/level_a", "zoneId": "z", "code": "7-1", "name": "A"},
                "a_coop": {"stageType": "ACTIVITY", "difficulty": "NORMAL", "levelId": "Obt/Main/level_a", "zoneId": "z", "code": "7-EX-1", "name": "A"},
                "tough": {"stageType": "MAIN", "difficulty": "NORMAL", "diffGroup": "TOUGH", "levelId": "Obt/Main/level_t", "zoneId": "z", "code": "10-2", "name": "T"},
                "easy": {"stageType": "MAIN", "difficulty": "NORMAL", "diffGroup": "EASY", "levelId": "Obt/Main/level_e", "zoneId": "z", "code": "9-1", "name": "E"},
                "story": {"stageType": "MAIN", "difficulty": "NORMAL", "levelId": null, "zoneId": "z", "code": "7-3", "name": "S"},
                "odd": {"stageType": "MAIN", "difficulty": "NORMAL", "levelId": "../../x?y", "zoneId": "z", "code": "7-4", "name": "O"}
            }}"#,
        )
        .unwrap();
        let zones: ZoneTable = serde_json::from_str(
            r#"{"zones": {"z": {"zoneNameFirst": "Episode 7", "zoneNameSecond": "The Birth of Tragedy", "zoneNameThird": "EPISODE 07"}}}"#,
        )
        .unwrap();
        let found = stages(&table, &zones);
        let rows: Vec<_> = found.iter().map(|s| (s.code.as_str(), s.area.as_str(), s.mode.as_str(), s.level.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("7-2", "Episode 7", "", "obt/main/level_b"),
                ("7-1", "Episode 7", "", "obt/main/level_a"),
                ("7-1", "Episode 7", "Challenge Mode", "obt/main/level_a"),
                ("7-1", "Episode 7", "Version 2", "obt/main/level_a_ex"),
                ("7-EX-1", "Episode 7", "", "obt/main/level_a"),
                ("10-2", "Episode 7", "Adverse Environment", "obt/main/level_t"),
            ]
        );
        assert_eq!(found[4].difficulty, Difficulty::Hard);
        assert_eq!(found[5].difficulty, Difficulty::Hard);
    }
}
