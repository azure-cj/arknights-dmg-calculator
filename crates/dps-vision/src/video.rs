//! Frames from a video or image file, decoded by ffmpeg.
//!
//! This is for testing on PC with recordings: the apps get frames from screen
//! capture instead. `ffmpeg` and `ffprobe` must be on the PATH.

use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};

use crate::frame::Frame;

/// Which part of the file to decode.
#[derive(Clone, Copy, Debug, Default)]
pub struct Span {
    /// Seconds from the start.
    pub start: f64,
    /// Seconds to decode; `None` for the rest of the file.
    pub length: Option<f64>,
    /// Frames per second to sample; `None` for every frame.
    pub fps: Option<f64>,
}

pub struct Video {
    child: Child,
    out: ChildStdout,
    width: usize,
    height: usize,
    buf: Vec<u8>,
    span: Span,
    index: u64,
}

impl Video {
    pub fn open(path: &Path, span: Span) -> io::Result<Self> {
        let (width, height) = probe_size(path)?;
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-v", "error", "-nostdin"]);
        if span.start > 0.0 {
            cmd.args(["-ss", &span.start.to_string()]);
        }
        cmd.arg("-i").arg(path);
        if let Some(t) = span.length {
            cmd.args(["-t", &t.to_string()]);
        }
        if let Some(fps) = span.fps {
            cmd.args(["-vf", &format!("fps={fps}")]);
        }
        cmd.args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"]);
        let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().map_err(|e| {
            io::Error::new(e.kind(), format!("can't run ffmpeg (is it installed and on the PATH?): {e}"))
        })?;
        let out = child.stdout.take().expect("stdout is piped");
        Ok(Self { child, out, width, height, buf: vec![0; width * height * 4], span, index: 0 })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// The next frame and its time in seconds from the start of the file, or
    /// `None` at the end.
    pub fn next_frame(&mut self) -> io::Result<Option<(f64, Frame<'_>)>> {
        let mut filled = 0;
        while filled < self.buf.len() {
            match self.out.read(&mut self.buf[filled..])? {
                0 if filled == 0 => return Ok(None),
                0 => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "ffmpeg stopped mid-frame")),
                n => filled += n,
            }
        }
        let time = match self.span.fps {
            Some(fps) => self.span.start + self.index as f64 / fps,
            // Without a fixed rate the true timestamps aren't known here;
            // callers that need them should pass an fps.
            None => self.span.start + self.index as f64 / 30.0,
        };
        self.index += 1;
        let frame = Frame::packed(self.width, self.height, &self.buf).expect("buffer matches the probed size");
        Ok(Some((time, frame)))
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn probe_size(path: &Path) -> io::Result<(usize, usize)> {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "csv=p=0:s=x"])
        .arg(path)
        .output()
        .map_err(|e| io::Error::new(e.kind(), format!("can't run ffprobe (is ffmpeg installed?): {e}")))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let bad = || io::Error::new(io::ErrorKind::InvalidData, format!("ffprobe couldn't read {}: {}", path.display(), text.trim()));
    let (w, h) = text.trim().lines().next().and_then(|l| l.split_once('x')).ok_or_else(bad)?;
    match (w.parse(), h.parse()) {
        (Ok(w), Ok(h)) if w > 0 && h > 0 => Ok((w, h)),
        _ => Err(bad()),
    }
}
