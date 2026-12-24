//! Shared core for the Arknights live DPS overlay.
//!
//! This crate has no platform code. The Android app (Kotlin, via JNI) and the
//! PC app (Tauri) both feed it the same things:
//!
//! 1. A squad of operators, each with a normal and a skill [`AttackProfile`].
//! 2. Battle events recognized from the screen ([`BattleEvent`]).
//! 3. Elapsed real time ([`Battle::tick`]).
//!
//! and both render the same [`BattleSnapshot`].
//!
//! All numbers are *estimates*: the game shows no damage numbers, so the
//! tracker multiplies theoretical DPS by the time each operator's skill is
//! on, assuming it always has a target. Normal attacks aren't counted.

pub mod battle;
pub mod damage;
pub mod stats;
pub mod team;

pub use battle::{Battle, BattleError, BattleEvent, BattleSnapshot, ExtraHit, HitWhen, OperatorSetup, OperatorSnapshot, ProcSkill};
pub use damage::{AttackProfile, DamageType, Enemy};
pub use stats::{Attributes, Build, PhaseStats};
pub use team::{Aura, AuraWhen, Reach, TeamEffect};
