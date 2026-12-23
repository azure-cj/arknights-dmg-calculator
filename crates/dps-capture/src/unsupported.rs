//! Systems where a window can't be watched. On Android the whole screen is
//! captured instead: see [`crate::fed`].

use dps_vision::Frame;

use crate::source::{CaptureError, Grab, Source, WindowInfo};

/// There are no windows to offer here.
pub fn list() -> Vec<WindowInfo> {
    Vec::new()
}

pub fn open(_id: u64) -> Result<WindowCapture, CaptureError> {
    Err(CaptureError::Unsupported("only Windows so far".into()))
}

/// Never made: [`open`] always fails here.
pub enum WindowCapture {}

impl Source for WindowCapture {
    fn grab(&mut self) -> Result<Grab, CaptureError> {
        match *self {}
    }

    fn picture(&self) -> Option<Frame<'_>> {
        match *self {}
    }
}
