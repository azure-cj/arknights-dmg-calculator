//! Pictures handed over from outside: on Android the system's screen capture
//! gives them to the app, on a thread of its own, and the watch takes them
//! from here.

use std::sync::{Arc, Mutex, MutexGuard};

use dps_vision::Frame;

use crate::source::{CaptureError, Grab, Source};

#[derive(Default)]
struct Slot {
    /// The newest picture, RGBA, rows packed.
    pixels: Vec<u8>,
    size: (usize, usize),
    /// It hasn't been taken yet.
    fresh: bool,
    /// No more pictures will come.
    ended: bool,
    /// Where the app's own panel lies over the pictures.
    cover: Option<[f64; 4]>,
}

/// The end pictures are put in at.
#[derive(Clone)]
pub struct Feed(Arc<Mutex<Slot>>);

/// The end the watch takes them from.
pub struct Fed {
    slot: Arc<Mutex<Slot>>,
    pixels: Vec<u8>,
    size: (usize, usize),
}

/// A feed and the source that shows what's put in it.
pub fn feed() -> (Feed, Fed) {
    let slot = Arc::default();
    (Feed(Arc::clone(&slot)), Fed { slot, pixels: Vec::new(), size: (0, 0) })
}

fn open(slot: &Mutex<Slot>) -> MutexGuard<'_, Slot> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Feed {
    /// Puts in a picture whose rows start `stride` bytes apart, in place of
    /// one that wasn't taken yet. `false` if it isn't a whole picture.
    pub fn push(&self, width: usize, height: usize, stride: usize, rgba: &[u8]) -> bool {
        // The last row may come without its padding, which `Frame` allows.
        let Ok(frame) = Frame::new(width, height, stride, rgba) else { return false };
        let mut slot = open(&self.0);
        slot.pixels.clear();
        for y in 0..height {
            slot.pixels.extend_from_slice(frame.row(y));
        }
        slot.size = (width, height);
        slot.fresh = true;
        true
    }

    /// Says where the app's own panel lies over the pictures from here on,
    /// if it does: see [`Source::cover`].
    pub fn cover(&self, cover: Option<[f64; 4]>) {
        open(&self.0).cover = cover;
    }

    /// Says that no more pictures will come: the watch ends.
    pub fn end(&self) {
        open(&self.0).ended = true;
    }
}

impl Source for Fed {
    fn grab(&mut self) -> Result<Grab, CaptureError> {
        let mut slot = open(&self.slot);
        if slot.ended {
            return Err(CaptureError::Ended);
        }
        if !std::mem::take(&mut slot.fresh) {
            return Ok(Grab::Nothing);
        }
        std::mem::swap(&mut slot.pixels, &mut self.pixels);
        self.size = slot.size;
        Ok(Grab::New)
    }

    fn picture(&self) -> Option<Frame<'_>> {
        Frame::packed(self.size.0, self.size.1, &self.pixels).ok()
    }

    fn cover(&self) -> Option<[f64; 4]> {
        open(&self.slot).cover
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_comes_out_as_it_went_in_without_its_padding() {
        let (feed, mut fed) = feed();
        assert!(fed.picture().is_none());
        assert_eq!(fed.grab(), Ok(Grab::Nothing));
        // Two rows of two pixels, 12 bytes apart; the last without padding.
        let rows = [1, 2, 3, 255, 4, 5, 6, 255, 9, 9, 9, 9, 7, 8, 9, 255, 10, 11, 12, 255];
        assert!(feed.push(2, 2, 12, &rows));
        assert_eq!(fed.grab(), Ok(Grab::New));
        let frame = fed.picture().unwrap();
        assert_eq!((frame.width(), frame.height()), (2, 2));
        assert_eq!((frame.rgb(1, 0), frame.rgb(0, 1), frame.rgb(1, 1)), ([4, 5, 6], [7, 8, 9], [10, 11, 12]));
        // Taken once; it can still be looked at.
        assert_eq!(fed.grab(), Ok(Grab::Nothing));
        assert!(fed.picture().is_some());
    }

    #[test]
    fn only_the_newest_picture_waits_and_its_size_may_change() {
        let (feed, mut fed) = feed();
        feed.push(1, 1, 4, &[1; 4]);
        feed.push(2, 1, 8, &[2; 8]);
        assert_eq!(fed.grab(), Ok(Grab::New));
        assert_eq!(fed.picture().map(|f| (f.width(), f.rgb(1, 0))), Some((2, [2, 2, 2])));
        assert_eq!(fed.grab(), Ok(Grab::Nothing));
        feed.push(1, 1, 4, &[3; 4]);
        assert_eq!(fed.grab(), Ok(Grab::New));
        assert_eq!(fed.picture().map(|f| (f.width(), f.rgb(0, 0))), Some((1, [3, 3, 3])));
    }

    #[test]
    fn a_broken_picture_is_left_out() {
        let (feed, mut fed) = feed();
        assert!(!feed.push(2, 2, 8, &[0; 15]));
        assert!(!feed.push(2, 2, 4, &[0; 64]));
        assert!(!feed.push(0, 2, 8, &[0; 16]));
        assert_eq!(fed.grab(), Ok(Grab::Nothing));
    }

    #[test]
    fn it_says_where_the_panel_is() {
        let (feed, fed) = feed();
        assert_eq!(fed.cover(), None);
        feed.cover(Some([0.0, 0.2, 0.1, 0.5]));
        assert_eq!(fed.cover(), Some([0.0, 0.2, 0.1, 0.5]));
        feed.cover(None);
        assert_eq!(fed.cover(), None);
    }

    #[test]
    fn the_end_ends_it() {
        let (feed, mut fed) = feed();
        feed.clone().end();
        assert_eq!(fed.grab(), Err(CaptureError::Ended));
    }
}
