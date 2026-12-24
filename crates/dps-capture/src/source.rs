//! Where the pictures of the game come from.

use std::fmt;

use dps_vision::Frame;
use serde::Serialize;

/// What a source has when it's asked for the game's picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    /// A new picture: [`Source::picture`] shows it.
    New,
    /// Nothing new since the last one. A screen that doesn't change sends no
    /// new pictures; the last one still shows what's there.
    Nothing,
    /// The game can't be seen right now (its window is minimised).
    Hidden,
}

/// Something that takes pictures of the game: a window on PC.
pub trait Source {
    /// Asks for the newest picture. Returns at once.
    fn grab(&mut self) -> Result<Grab, CaptureError>;

    /// The last picture taken, if any was.
    fn picture(&self) -> Option<Frame<'_>>;

    /// Where the pictures are taken from on the screen right now, for
    /// sources that are somewhere on it.
    fn place(&self) -> Option<Place> {
        None
    }

    /// Where something of this app's own lies over the pictures (the panel
    /// over the game on a phone, which the capture sees too): left, top,
    /// right and bottom, in parts of their width and height. What's under
    /// it can't be read.
    fn cover(&self) -> Option<[f64; 4]> {
        None
    }
}

/// Where the game's picture is on the screen, in the screen's own pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// The game's program, or this one, is the one in use: the window the
    /// player is working in belongs to it.
    pub front: bool,
}

/// A window that could be the game's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WindowInfo {
    /// What [`crate::open`] takes to watch this window.
    pub id: u64,
    pub title: String,
    /// The program the window belongs to, without its folder or ".exe".
    pub app: String,
    /// The size of its inside in pixels; 0 by 0 while it's minimised.
    pub width: u32,
    pub height: u32,
    pub minimized: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureError {
    /// The window was closed.
    Closed,
    /// The device stopped sharing its screen.
    Ended,
    /// Windows can't be watched on this system.
    Unsupported(String),
    Failed(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => write!(f, "the game window was closed"),
            Self::Ended => write!(f, "screen sharing was turned off"),
            Self::Unsupported(why) => write!(f, "this system can't watch a window: {why}"),
            Self::Failed(why) => write!(f, "watching the window failed: {why}"),
        }
    }
}

impl std::error::Error for CaptureError {}
