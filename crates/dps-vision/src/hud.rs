//! The buttons in the top-right corner of the battle screen: game speed
//! ("1X" over one arrow, "2X" over two) and pause (two upright bars, which
//! turn into a play triangle while paused).
//!
//! Sizes are measured from the pause icon itself, so the same code works on
//! any screen shape and resolution, and with the black bars recordings add.

use crate::blobs::{Blob, Mask};
use crate::frame::{game_area, Frame, Rect};

/// Height of a pause bar on a 1920x1080 16:9 screen.
const REFERENCE_BAR_HEIGHT: f64 = 39.0;

/// Minimum channel value for the HUD's white icons.
const WHITE: u8 = 190;

/// Game speed while an operator is selected or a card is being placed, at
/// either speed setting. Measured from recordings: the DP bar fills at 0.20
/// of its 1x rate while the operator panel is open (FlSP_pnkjss 201-207 s,
/// at 1x) and 0.21 while placing operators at 2x (iNjTIJvJI48 23-24 s and
/// 88-89 s).
pub const SELECT_SPEED: f64 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    X1,
    X2,
}

impl Speed {
    pub fn factor(self) -> f64 {
        match self {
            Self::X1 => 1.0,
            Self::X2 => 2.0,
        }
    }
}

/// What the HUD shows on one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudState {
    /// Normal play at this speed.
    Running(Speed),
    /// An operator is selected or a card is being placed: the speed button
    /// shows only its arrows and the game runs at [`SELECT_SPEED`].
    Selecting,
    Paused,
    /// No battle HUD: menus, loading, the results screen.
    Absent,
}

impl HudState {
    /// Game seconds per real second, or `None` while the clock is stopped.
    pub fn clock_speed(self) -> Option<f64> {
        match self {
            Self::Running(s) => Some(s.factor()),
            Self::Selecting => Some(SELECT_SPEED),
            Self::Paused | Self::Absent => None,
        }
    }
}

/// Where the HUD is on this screen, found from a frame where it's bright.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub game: Rect,
    /// The two bars of the pause icon, left then right.
    pub bars: [Rect; 2],
    /// HUD size relative to a 1920x1080 screen.
    pub scale: f64,
}

impl Layout {
    /// Center of the pause icon.
    pub fn pause_center(&self) -> (f64, f64) {
        let [l, r] = self.bars;
        ((l.x as f64 + (r.x + r.w) as f64) / 2.0, (l.y as f64 + (l.y + l.h) as f64) / 2.0)
    }

    pub fn bar_height(&self) -> f64 {
        (self.bars[0].h + self.bars[1].h) as f64 / 2.0
    }

    /// A rectangle given in reference pixels relative to the pause icon's
    /// center, clipped to the game area.
    pub fn around_pause(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        let (cx, cy) = self.pause_center();
        self.clip(cx + x0 * self.scale, cy + y0 * self.scale, cx + x1 * self.scale, cy + y1 * self.scale)
    }

    fn clip(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        let g = self.game;
        let cx = |v: f64| (v.round().max(g.x as f64) as usize).min(g.x + g.w);
        let cy = |v: f64| (v.round().max(g.y as f64) as usize).min(g.y + g.h);
        let (ax, ay, bx, by) = (cx(x0), cy(y0), cx(x1), cy(y1));
        Rect { x: ax, y: ay, w: bx.saturating_sub(ax), h: by.saturating_sub(ay) }
    }

    /// The pause icon's box grown by `margin` bar heights on each side.
    fn icon_area(&self, margin: f64) -> Rect {
        let [l, r] = self.bars;
        let m = margin * self.bar_height();
        self.clip(l.x as f64 - m, l.y.min(r.y) as f64 - m, (r.x + r.w) as f64 + m, (l.y + l.h).max(r.y + r.h) as f64 + m)
    }
}

/// Reads the HUD on one frame. `layout` is the last layout seen; it's updated
/// whenever the pause bars show brightly, and used to read the frames where
/// they don't (dimmed or paused).
pub fn read(frame: &Frame, layout: &mut Option<Layout>) -> HudState {
    let Some(game) = game_area(frame) else {
        return HudState::Absent;
    };
    if let Some(found) = find_layout(frame, game) {
        *layout = Some(found);
        return match read_speed(frame, &found) {
            Some(speed) => HudState::Running(speed),
            None => HudState::Selecting,
        };
    }
    let Some(known) = layout.filter(|l| l.game == game) else {
        return HudState::Absent;
    };
    if play_icon_visible(frame, &known) {
        HudState::Paused
    } else if dim_bars_visible(frame, &known) {
        HudState::Selecting
    } else {
        HudState::Absent
    }
}

/// Finds the pause icon (two upright white bars side by side, the rightmost
/// such pair near the top-right corner) and with it the HUD's size.
pub fn find_layout(frame: &Frame, game: Rect) -> Option<Layout> {
    let corner = Rect { x: game.x + game.w * 3 / 4, y: game.y, w: game.w / 4, h: game.h / 6 };
    let mask = Mask::new(frame, corner, is_white);
    let bars = upright_bars(&mask.blobs(12), game.h as f64 * 0.02, game.h as f64 * 0.08);
    let bars = rightmost_pair(&bars)?;
    let height = (bars[0].h + bars[1].h) as f64 / 2.0;
    Some(Layout { game, bars, scale: height / REFERENCE_BAR_HEIGHT })
}

fn upright_bars(blobs: &[Blob], min_h: f64, max_h: f64) -> Vec<Rect> {
    blobs
        .iter()
        .filter(|b| {
            let (w, h) = (b.rect.w as f64, b.rect.h as f64);
            h >= min_h && h <= max_h && (1.2..=2.4).contains(&(h / w)) && b.fill() >= 0.5
        })
        .map(|b| b.rect)
        .collect()
}

fn rightmost_pair(bars: &[Rect]) -> Option<[Rect; 2]> {
    let mut best: Option<[Rect; 2]> = None;
    for &l in bars {
        for &r in bars {
            if r.x <= l.x {
                continue;
            }
            let h = l.h.max(r.h) as f64;
            let gap = r.x as f64 - (l.x + l.w) as f64;
            let paired = (l.h as f64 - r.h as f64).abs() <= 0.15 * h
                && (l.y as f64 - r.y as f64).abs() <= 0.15 * h
                && (l.w as f64 - r.w as f64).abs() <= 0.35 * l.w.max(r.w) as f64
                && gap >= 0.04 * h
                && gap <= 0.45 * h;
            if paired && best.is_none_or(|[_, br]| r.x > br.x) {
                best = Some([l, r]);
            }
        }
    }
    best
}

/// Reads "1X"/"2X" from the speed button left of the pause icon. `None` when
/// the button shows only its arrows (an operator is selected) or something
/// covers it.
pub fn read_speed(frame: &Frame, layout: &Layout) -> Option<Speed> {
    // Reference: pause icon centre (1822, 72); speed text spans x 1640-1706,
    // y 39-73, the arrows x 1657-1700, y 81-103.
    let area = layout.around_pause(-205.0, -45.0, -95.0, 45.0);
    if area.w == 0 || area.h == 0 {
        return None;
    }
    let s = layout.scale;
    let (_, cy) = layout.pause_center();
    let blobs = Mask::new(frame, area, is_white).blobs((25.0 * s * s).ceil() as usize);
    // Text sits above the icon's centre line, the arrows below it.
    let near = |v: f64, want: f64| (v - want).abs() <= want * 0.3;
    // The two arrows of 2x usually touch, but compression can split them, so
    // measure all arrow shapes together.
    let arrows = blobs
        .iter()
        .filter(|b| b.center_y() > cy + 8.0 * s && near(b.rect.h as f64, 22.0 * s))
        .map(|b| (b.rect.x, b.rect.y, b.rect.x + b.rect.w, b.rect.y + b.rect.h))
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
        .and_then(|(x0, y0, x1, y1)| {
            let ratio = (x1 - x0) as f64 / (y1 - y0) as f64;
            if ratio >= 1.55 {
                Some(Speed::X2)
            } else if ratio <= 1.4 {
                Some(Speed::X1)
            } else {
                None
            }
        });
    let text: Vec<&Blob> = blobs.iter().filter(|b| b.center_y() < cy && near(b.rect.h as f64, 34.0 * s)).collect();
    // The leftmost text shape is the digit, unless it merged with the X.
    let digit = text.iter().min_by_key(|b| b.rect.x).and_then(|d| {
        let ratio = d.rect.w as f64 / d.rect.h as f64;
        if ratio <= 0.68 {
            Some(Speed::X1)
        } else if ratio <= 0.95 {
            Some(Speed::X2)
        } else {
            None
        }
    });
    match (arrows, digit) {
        (Some(a), Some(d)) => (a == d).then_some(a),
        // The digit can merge with the X; the arrows decide then.
        (Some(a), None) => (!text.is_empty()).then_some(a),
        (None, d) => d,
    }
}

/// The play triangle that replaces the pause bars while paused.
fn play_icon_visible(frame: &Frame, layout: &Layout) -> bool {
    let h = layout.bar_height();
    let mask = Mask::new(frame, layout.icon_area(0.3), is_white);
    mask.blobs((20.0 * layout.scale * layout.scale).ceil() as usize).iter().any(|b| {
        let r = b.rect;
        let ratio = r.w as f64 / r.h as f64;
        if !(r.h as f64 >= 0.7 * h && r.h as f64 <= 1.15 * h && (0.9..=1.6).contains(&ratio)) {
            return false;
        }
        if !(0.3..=0.65).contains(&b.fill()) {
            return false;
        }
        // Pointing right: the left half holds most of the pixels.
        let half = r.w / 2;
        let left = mask.count_in(Rect { x: r.x, y: r.y, w: half, h: r.h });
        let right = mask.count_in(Rect { x: r.x + half, y: r.y, w: r.w - half, h: r.h });
        left as f64 >= 1.6 * right as f64
    })
}

/// The pause bars, still in place but dimmed with the rest of the screen
/// (while a card is being placed).
fn dim_bars_visible(frame: &Frame, layout: &Layout) -> bool {
    let area = layout.icon_area(0.3);
    let mut lumas: Vec<u8> =
        (area.y..area.y + area.h).flat_map(|y| (area.x..area.x + area.w).map(move |x| (x, y))).map(|(x, y)| frame.luma(x, y)).collect();
    if lumas.is_empty() {
        return false;
    }
    lumas.sort_unstable();
    let bright = lumas[lumas.len() * 95 / 100];
    if bright < 50 {
        return false;
    }
    let threshold = (bright as f64 * 0.6) as u8;
    let mask = Mask::new(frame, area, |[r, g, b]| ((r as u32 * 77 + g as u32 * 150 + b as u32 * 29) >> 8) as u8 >= threshold);
    let h = layout.bar_height();
    let bars = upright_bars(&mask.blobs(12), 0.85 * h, 1.15 * h);
    // Both bars where they were.
    let tolerance = (0.2 * h).max(2.0) as i64;
    let close = |a: Rect, b: Rect| (a.x as i64 - b.x as i64).abs() <= tolerance && (a.y as i64 - b.y as i64).abs() <= tolerance;
    layout.bars.iter().all(|&want| bars.iter().any(|&got| close(got, want)))
}

/// How full the DP bar under the DP counter is, 0-1: it fills once per DP,
/// which in most stages is once per game second, so it doubles as a check on
/// the game clock. `None` while something covers it (placing an operator
/// hides it for a moment). It stops moving once DP reaches 99.
///
/// The bar ends at the right edge, 169 reference pixels long, 240 above the
/// bottom of the game area.
pub fn dp_bar_fill(frame: &Frame, layout: &Layout) -> Option<f64> {
    let g = layout.game;
    let s = layout.scale;
    let len = 169.0 * s;
    let right = g.x + g.w;
    let x0 = right as f64 - len;
    let yc = (g.y + g.h) as f64 - 240.0 * s;
    let mut end: Option<usize> = None;
    for dy in -5i32..=5 {
        let y = (yc + dy as f64 * s).round();
        if y < g.y as f64 || y >= (g.y + g.h) as f64 {
            continue;
        }
        let y = y as usize;
        if let Some(x) = (x0.max(0.0) as usize..right).rev().find(|&x| frame.luma(x, y) >= 200) {
            end = Some(end.map_or(x, |e| e.max(x)));
        }
    }
    // No white at all means the bar is covered: a fresh bar already shows a
    // few pixels by the next frame.
    end.map(|e| ((e as f64 - x0 + 1.0) / len).clamp(0.0, 1.0))
}

/// Brightness of the pause icon's bars, as the 75th percentile of the pixels
/// in their boxes. About 245 normally; lower when the screen is dimmed.
pub fn bar_brightness(frame: &Frame, layout: &Layout) -> u8 {
    let mut lumas: Vec<u8> = layout
        .bars
        .iter()
        .flat_map(|r| (r.y..r.y + r.h).flat_map(move |y| (r.x..r.x + r.w).map(move |x| (x, y))))
        .map(|(x, y)| frame.luma(x, y))
        .collect();
    if lumas.is_empty() {
        return 0;
    }
    lumas.sort_unstable();
    lumas[lumas.len() * 3 / 4]
}

fn is_white([r, g, b]: [u8; 3]) -> bool {
    r.min(g).min(b) >= WHITE
}

#[cfg(test)]
mod tests {
    //! Checks on the HUD drawn from simple shapes (see `testing::Screen`).

    use super::*;
    use crate::testing::{full_hd, Screen, WHITE_PX};

    fn read_fresh(screen: &Screen) -> HudState {
        read(&screen.frame(), &mut None)
    }

    #[test]
    fn reads_both_speeds() {
        for speed in [Speed::X1, Speed::X2] {
            let mut s = full_hd();
            s.pause_bars(WHITE_PX);
            s.speed(speed);
            assert_eq!(read_fresh(&s), HudState::Running(speed), "{speed:?}");
            let layout = find_layout(&s.frame(), s.game).unwrap();
            assert!((layout.scale - 1.0).abs() < 0.03, "scale {}", layout.scale);
        }
    }

    #[test]
    fn works_on_other_screen_shapes() {
        // A 16:10 screen, and a phone recording letterboxed into 16:9.
        let shapes = [
            Screen::new(1728, 1080, Rect { x: 0, y: 0, w: 1728, h: 1080 }),
            Screen::new(1920, 1080, Rect { x: 0, y: 108, w: 1920, h: 864 }),
        ];
        for mut s in shapes {
            s.pause_bars(WHITE_PX);
            s.speed(Speed::X2);
            assert_eq!(read_fresh(&s), HudState::Running(Speed::X2), "game {:?}", s.game);
            let layout = find_layout(&s.frame(), s.game).unwrap();
            assert!((layout.scale - s.scale).abs() < 0.04, "scale {} for {:?}", layout.scale, s.game);
        }
    }

    #[test]
    fn arrows_alone_mean_an_operator_is_selected() {
        let mut s = full_hd();
        s.pause_bars(WHITE_PX);
        s.play(1647.0, 61.0, 22.0, 22.0);
        s.play(1669.0, 61.0, 22.0, 22.0);
        assert_eq!(read_fresh(&s), HudState::Selecting);
    }

    #[test]
    fn dimmed_and_paused_screens_use_the_last_layout() {
        let mut bright = full_hd();
        bright.pause_bars(WHITE_PX);
        bright.speed(Speed::X1);
        let mut layout = None;
        assert_eq!(read(&bright.frame(), &mut layout), HudState::Running(Speed::X1));

        let mut dim = full_hd();
        dim.pause_bars([128, 128, 132]);
        assert_eq!(read(&dim.frame(), &mut layout), HudState::Selecting);
        // Without a layout from an earlier frame there's nothing to go on.
        assert_eq!(read_fresh(&dim), HudState::Absent);

        let mut paused = full_hd();
        paused.play(1802.0, 54.0, 45.0, 38.0);
        paused.speed(Speed::X1);
        assert_eq!(read(&paused.frame(), &mut layout), HudState::Paused);

        assert_eq!(read(&full_hd().frame(), &mut layout), HudState::Absent);
    }

    #[test]
    fn reads_the_dp_bar() {
        let mut s = full_hd();
        s.pause_bars(WHITE_PX);
        s.speed(Speed::X2);
        let layout = find_layout(&s.frame(), s.game).unwrap();
        assert_eq!(dp_bar_fill(&s.frame(), &layout), None);
        // 40% of a 169 px bar that ends at the right edge, at y 840.
        s.rect(1751.0, 838.0, 169.0 * 0.4, 4.0, WHITE_PX);
        let fill = dp_bar_fill(&s.frame(), &layout).unwrap();
        assert!((fill - 0.4).abs() < 0.02, "fill {fill}");
    }

    #[test]
    fn clock_speed_follows_the_state() {
        assert_eq!(HudState::Running(Speed::X2).clock_speed(), Some(2.0));
        assert_eq!(HudState::Selecting.clock_speed(), Some(SELECT_SPEED));
        assert_eq!(HudState::Paused.clock_speed(), None);
        assert_eq!(HudState::Absent.clock_speed(), None);
    }
}
