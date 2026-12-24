//! Imports Arknights game data and builds [`dps_core::OperatorSetup`]s from it.
//!
//! Two stages:
//!
//! 1. **Convert** (offline, once per game update): read the raw `excel` tables
//!    with [`Tables::load`] and turn them into a compact [`GameData`] with
//!    [`convert()`]. The `akdata export` command writes it to a JSON bundle.
//! 2. **Set up** (in the apps): load the bundle with [`load_bundle`], find an
//!    operator, and call [`OperatorData::setup`] with the player's
//!    [`BuildChoice`] to get the profiles the live tracker uses.
//!
//! Skills and talents are read generically from their parameters, with the
//! game's own descriptions deciding what a parameter means where its name
//! alone doesn't (charges, dodge chances, conditions). Anything that can
//! change damage but isn't modeled is listed in `unhandled`, so the apps can
//! mark those numbers as approximate. Traits and module trait/talent upgrades
//! aren't applied yet.

pub mod convert;
mod fixes;
mod forms;
pub mod images;
pub mod model;
pub mod raw;
mod setup;
mod team;
pub mod stages;
mod text;

pub use convert::{convert, load_bundle, LoadError, Tables, TABLES};
pub use images::{ImageIndex, ImageKind, OperatorImages};
pub use model::{
    Effects, ExtraEffect, ExtraWhen, GameData, ModuleData, OperatorData, SkillData, SkillKind, SkillLevel, SpRecovery, TalentData,
    TalentUpgrade, TalentWhen, TeamBoost, TeamData, TeamVersion, TraitData, FORMAT,
};
pub use team::listed as team_listed;
pub use setup::{BuildChoice, BuildError, ModuleChoice};
pub use forms::EnemyForm;
pub use stages::{level_url, EnemyData, EnemyRank, EnemyStats, Stage, StageEnemy};

/// Servers with published game data, and where their tables live.
pub const SERVERS: [&str; 5] = ["en", "cn", "jp", "kr", "tw"];

/// Where the raw tables for `server` can be downloaded from.
pub fn table_url(server: &str, table: &str) -> String {
    let folder = if table == convert::ENEMY_DATABASE { "levels/enemydata" } else { "excel" };
    format!("https://raw.githubusercontent.com/ArknightsAssets/ArknightsGamedata/master/{server}/gamedata/{folder}/{table}")
}
