//! Reads the Arknights battle screen and turns what it sees into
//! [`dps_core::BattleEvent`]s for the live tracker.
//!
//! Frames come from Android's screen capture or a PC window capture; for
//! testing they come from recordings decoded with ffmpeg. Nothing here reads
//! the game's memory: everything is worked out from pixels.
//!
//! It reads the game clock (speed, the slow motion while an operator is
//! selected, pause, and whether a battle is on screen) and, given the squad's
//! avatars, which operators are placed, when they leave the field, and when
//! their skills start and end.

pub mod blobs;
pub mod cards;
pub mod deploys;
pub mod field;
pub mod frame;
pub mod hud;
pub mod live;
pub mod reader;
pub mod skills;
pub mod squad;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod video;

pub use blobs::{Blob, Mask};
pub use cards::{keep_hidden, read_bar, Bar, Card};
pub use field::{read_bars, FieldBar, SkillBar};
pub use frame::{game_area, Frame, FrameError, Rect};
pub use hud::{HudState, Layout, Speed, SELECT_SPEED};
pub use live::Live;
pub use reader::Reader;
pub use squad::Squad;
