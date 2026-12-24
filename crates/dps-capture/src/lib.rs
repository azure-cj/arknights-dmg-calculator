//! Watches the game live, on PC and on a phone.
//!
//! [`window::list`] names the windows on screen and [`window::open`] takes
//! pictures of one: an emulator's, or scrcpy's showing a phone. [`watch::run`]
//! feeds those pictures to the screen reader's live session
//! ([`dps_vision::Live`]) and hands out the numbers for the overlay a few
//! times a second. On Android the system hands the screen's pictures to the
//! app, which puts them into a [`fed::feed`]. [`Picture`] decodes the avatars the reader recognises
//! the operators by.
//!
//! ```no_run
//! use std::sync::atomic::AtomicBool;
//! use std::sync::mpsc::channel;
//!
//! use dps_capture::watch::{self, Report};
//! use dps_capture::window;
//! use dps_core::Enemy;
//! use dps_vision::{Live, Squad};
//!
//! let game = window::list().into_iter().find(|w| w.title.contains("Arknights")).expect("the game is open");
//! let source = window::open(game.id).expect("the window can be watched");
//! let live = Live::new(Squad::new(), Vec::new(), Enemy { def: 0.0, res: 0.0 });
//! let (_ask, controls) = channel();
//! watch::run(source, live, &AtomicBool::new(false), &controls, |report| {
//!     if let Report::Update(update) = report {
//!         println!("{:?}: {:.0} damage", update.screen, update.battle.team_total_damage);
//!     }
//! })
//! .expect("watched until the window closed");
//! ```

pub mod fed;
pub mod picture;
pub mod source;
pub mod watch;

#[cfg(not(windows))]
mod unsupported;
#[cfg(windows)]
mod wgc;

/// The game's window: which ones there are, and watching one.
pub mod window {
    #[cfg(not(windows))]
    pub use crate::unsupported::{list, open, WindowCapture};
    #[cfg(windows)]
    pub use crate::wgc::{list, open, WindowCapture};

    /// Whether this system's windows can be watched at all.
    pub const SUPPORTED: bool = cfg!(windows);
}

pub use picture::{Picture, PictureError};
pub use source::{CaptureError, Grab, Place, Source, WindowInfo};
pub use watch::{Bars, Control, Report, Screen, Update, Watch};
