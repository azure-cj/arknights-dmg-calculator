//! The deploy bar along the bottom of the battle screen: one card for each
//! operator, summon or stage device that can be placed.
//!
//! Each card has two boxes along its top edge, the class icon on a light box
//! and the DP cost on a dark one, and the operator's avatar below them. While
//! an operator waits to be redeployed, a red panel with a countdown replaces
//! the avatar. The cards are packed against the right edge of the screen,
//! so finding the boxes gives the size and place of every card.

use crate::frame::{Frame, Rect};
use crate::hud::Layout;

/// Card width, which is also the distance from one card to the next, on a
/// 1920x1080 screen.
pub const CARD_WIDTH: f64 = 160.0;
/// Card height on a 1920x1080 screen, from the coloured line along its top
/// to the bottom of the screen.
pub const CARD_HEIGHT: f64 = 167.0;

/// Where the light class box ends and the dark cost box starts, from the
/// card's left edge. The class box spans x 40-80, the cost box 80-121, both
/// y 3-40.
const BOX_EDGE: f64 = 80.0;

/// The avatar area sampled for telling cards apart: below the boxes, inside
/// the card's sides, and above the small icon in its bottom-left corner.
pub const GRID_LEFT: f64 = 10.0;
pub const GRID_TOP: f64 = 46.0;
pub const GRID_COLUMNS: usize = 35;
pub const GRID_ROWS: usize = 25;
/// Cell size on a 1920x1080 screen.
pub const CELL: f64 = 4.0;

/// The class icon box, sampled the same way for telling cooldown cards
/// apart (they show no avatar).
const ICON_LEFT: f64 = 42.0;
const ICON_TOP: f64 = 6.0;
const ICON_COLUMNS: usize = 9;
const ICON_ROWS: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// Place in the bar, counting from the right edge (0 is the rightmost).
    pub slot: usize,
    /// From the coloured line along the top to the bottom of the game area.
    pub rect: Rect,
    /// Card size relative to a 1920x1080 screen.
    pub scale: f64,
    /// Waiting to be redeployed: a red panel with a countdown shows instead
    /// of the avatar.
    pub cooldown: bool,
    /// Mean colour of each cell of the avatar area, row by row
    /// ([`GRID_COLUMNS`] x [`GRID_ROWS`]).
    pub cells: Vec<[f32; 3]>,
    /// Brightness of the class icon box, cell by cell.
    pub icon: Vec<f32>,
}

/// The cards seen on one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bar {
    /// Right to left, as they're packed. A missing slot means that card
    /// couldn't be seen (something covered it), or the background behind
    /// the bar looked like a card's boxes.
    pub cards: Vec<Card>,
}

impl Bar {
    /// How many cards sit side by side from the right edge with no gap.
    pub fn packed(&self) -> usize {
        self.cards.iter().enumerate().take_while(|(i, c)| c.slot == *i).count()
    }
}

/// Reads the deploy bar. `layout` gives the game area and a first guess of
/// the HUD size; the cards themselves give the exact size.
pub fn read_bar(frame: &Frame, layout: &Layout) -> Bar {
    let g = layout.game;
    let guess = layout.scale;
    let (right, bottom) = (g.x + g.w, g.y + g.h);
    // A band of rows across both boxes, inside them even when the guess is
    // a few percent off.
    let top = bottom as f64 - CARD_HEIGHT * guess;
    let (y0, y1) = ((top + 11.0 * guess).round() as usize, (top + 31.0 * guess).round() as usize);
    if y0 < g.y || y1 <= y0 || y1 > bottom {
        return Bar::default();
    }
    let profile: Vec<f32> = (g.x..right)
        .map(|x| (y0..y1).map(|y| frame.luma(x, y) as f32).sum::<f32>() / (y1 - y0) as f32)
        .collect();
    let headers: Vec<(f64, f32)> = box_edges(&profile)
        .into_iter()
        .map(|(i, strength)| ((g.x + i) as f64, strength))
        .filter(|&(x, _)| looks_like_boxes(frame, x, y0, y1) && line_above(frame, x, top, guess).is_some())
        .collect();

    // A header at x belongs to the card k places from the right edge, where
    // x = right - (160k + 80) * scale. Each one gives a measure of the scale.
    let right_f = right as f64;
    let mut scales: Vec<f64> = headers
        .iter()
        .filter_map(|&(x, _)| {
            let d = right_f - x;
            let k = ((d / guess - BOX_EDGE) / CARD_WIDTH).round();
            if k < 0.0 {
                return None;
            }
            let scale = d / (CARD_WIDTH * k + BOX_EDGE);
            ((scale / guess - 1.0).abs() < 0.08).then_some(scale)
        })
        .collect();
    if scales.is_empty() {
        return Bar::default();
    }
    scales.sort_by(f64::total_cmp);
    let scale = scales[scales.len() / 2];

    // The strongest header in each slot that sits where a card would.
    let pitch = CARD_WIDTH * scale;
    let mut slots: Vec<Option<f32>> = Vec::new();
    for &(x, strength) in &headers {
        let k = (right_f - x - BOX_EDGE * scale) / pitch;
        let slot = k.round();
        if slot < 0.0 || (k - slot).abs() * pitch > 3.0 + 0.02 * pitch {
            continue;
        }
        let slot = slot as usize;
        if slots.len() <= slot {
            slots.resize(slot + 1, None);
        }
        if slots[slot].is_none_or(|s| strength > s) {
            slots[slot] = Some(strength);
        }
    }
    let card_top = (bottom as f64 - CARD_HEIGHT * scale).round().max(g.y as f64) as usize;
    let cards = (0..slots.len())
        .filter(|&k| slots[k].is_some())
        .map(|k| {
            let left = right_f - pitch * (k + 1) as f64;
            read_card(frame, k, left, card_top, bottom, scale)
        })
        .collect();
    Bar { cards }
}

/// How alike the place a card was in must still look for the card to count
/// as still there when its boxes can't be found.
const STILL_THERE: f64 = 0.85;

/// Puts back cards that are missing from the left end of `bar` although the
/// frame still shows them. `seen` holds each card as it was last found.
///
/// Cards are found by the two boxes along their top edge. With a mouse
/// pointer over those, the leftmost card would seem to have left the bar,
/// as it does when its operator is placed. It hasn't if the place it was in
/// still looks as it did. (A card hidden in the middle leaves a gap, which
/// says as much by itself.)
pub fn keep_hidden(frame: &Frame, bar: &mut Bar, seen: &[Card]) {
    let mut next = bar.cards.iter().map(|c| c.slot + 1).max().unwrap_or(0);
    while let Some(old) = seen.iter().find(|c| c.slot == next) {
        let (bottom, right) = (old.rect.y + old.rect.h, old.rect.x + old.rect.w);
        if bottom > frame.height() || right > frame.width() {
            break;
        }
        let now = read_card(frame, old.slot, old.rect.x as f64, old.rect.y, bottom, old.scale);
        if !still_there(old, &now) {
            break;
        }
        bar.cards.push(now);
        next += 1;
    }
}

/// Whether `now`, read where the card `old` was, still shows that card.
/// Under the red panel of a cooldown card the countdown and its ring keep
/// changing, so only the panel around them is compared, each colour by
/// itself: that holds too across the moment the cooldown ends.
fn still_there(old: &Card, now: &Card) -> bool {
    if !old.cooldown && !now.cooldown {
        return correlation(&old.cells, &now.cells, None).is_some_and(|r| r >= STILL_THERE);
    }
    let dull = |c: &[f32; 3]| c[1] < 100.0 && c[2] < 100.0;
    let panel: Vec<bool> = old.cells.iter().zip(&now.cells).map(|(a, b)| dull(a) && dull(b)).collect();
    tinted_correlation(&old.cells, &now.cells, &panel).is_some_and(|r| r >= STILL_THERE)
}

/// Columns where a light stretch meets a dark one: the edge between a
/// card's class box and its cost box. Returns the first dark column and how
/// much darker it is.
fn box_edges(profile: &[f32]) -> Vec<(usize, f32)> {
    let mean = |s: &[f32]| s.iter().sum::<f32>() / s.len() as f32;
    let n = profile.len();
    let strength: Vec<f32> = (0..n)
        .map(|i| {
            if i < 4 || i + 5 > n {
                return 0.0;
            }
            let (light, dark) = (mean(&profile[i - 4..i]), mean(&profile[i + 1..i + 5]));
            if dark_enough(light as f64, dark as f64) {
                light - dark
            } else {
                0.0
            }
        })
        .collect();
    let mut edges = Vec::new();
    for i in 0..n {
        let e = strength[i];
        if e < 30.0 {
            continue;
        }
        let near = i.saturating_sub(3)..(i + 4).min(n);
        if near.clone().any(|j| strength[j] > e || (strength[j] == e && j < i)) {
            continue;
        }
        // The exact edge: the biggest drop from one column to the next.
        let first_dark = (i.saturating_sub(2).max(1)..(i + 3).min(n))
            .max_by(|&a, &b| (profile[a - 1] - profile[a]).total_cmp(&(profile[b - 1] - profile[b])))
            .unwrap_or(i);
        edges.push((first_dark, e));
    }
    edges
}

/// Whether the dark side of an edge could be the cost box. The box is
/// see-through: over a bright avatar or effect it's only fairly dark, but
/// still much darker than the class box next to it.
fn dark_enough(light: f64, dark: f64) -> bool {
    dark <= 70.0 || dark <= 0.65 * light
}

/// Whether the edge at column `x` (its first dark column) runs straight down
/// through every row of the band, light on the left and dark on the right,
/// the way the edge between the two boxes does. The icon and the digits sit
/// away from that edge, so they don't get in the way; edges inside an
/// avatar rarely stay this straight.
fn looks_like_boxes(frame: &Frame, x: f64, y0: usize, y1: usize) -> bool {
    let x = x.round() as usize;
    if x < 4 || x + 4 > frame.width() {
        return false;
    }
    let mean = |a: usize, b: usize, y: usize| (a..b).map(|x| frame.luma(x, y) as f64).sum::<f64>() / (b - a) as f64;
    let straight = (y0..y1)
        .filter(|&y| {
            let (light, dark) = (mean(x - 4, x, y), mean(x + 1, x + 4, y));
            light >= 50.0 && light - dark >= 30.0 && dark_enough(light, dark)
        })
        .count();
    straight * 5 >= (y1 - y0) * 4
}

/// The thin coloured line along the top of a card, right above the dark cost
/// box: bright rows, then dark ones. Looks for it within a few pixels of
/// `top` over the cost box right of the edge at `x`, and returns the row
/// where the box starts.
fn line_above(frame: &Frame, x: f64, top: f64, scale: f64) -> Option<usize> {
    let (x0, x1) = ((x + 2.0 * scale).round() as usize, ((x + 38.0 * scale).round() as usize).min(frame.width()));
    if x1 <= x0 {
        return None;
    }
    let row = |y: usize| (x0..x1).map(|x| frame.luma(x, y) as f64).sum::<f64>() / (x1 - x0) as f64;
    let (from, to) = ((top - 6.0 * scale).round().max(3.0) as usize, (top + 9.0 * scale).round() as usize);
    let mut best: Option<(usize, f64)> = None;
    for y in from..to.min(frame.height().saturating_sub(3)) {
        let line = (row(y - 3) + row(y - 2) + row(y - 1)) / 3.0;
        let dark = (row(y + 1) + row(y + 2) + row(y + 3)) / 3.0;
        if line >= 60.0 && line - dark >= 40.0 && dark_enough(line, dark) && best.is_none_or(|(_, d)| line - dark > d) {
            best = Some((y, line - dark));
        }
    }
    best.map(|(y, _)| y)
}

fn read_card(frame: &Frame, slot: usize, left: f64, top: usize, bottom: usize, scale: f64) -> Card {
    let top_f = top as f64;
    let cells = grid(frame, left, top_f, scale, GRID_LEFT, GRID_TOP, GRID_COLUMNS, GRID_ROWS);
    let icon = grid(frame, left, top_f, scale, ICON_LEFT, ICON_TOP, ICON_COLUMNS, ICON_ROWS)
        .into_iter()
        .map(|[r, g, b]| (r * 77.0 + g * 150.0 + b * 29.0) / 256.0)
        .collect();
    // The cooldown panel is a dull red; the ring and countdown on it are
    // white, so most but not all cells are red.
    let red = cells.iter().filter(|&&[r, g, b]| r >= 45.0 && r >= 1.7 * g && r >= 1.7 * b).count();
    let cooldown = red as f64 >= 0.45 * cells.len() as f64;
    Card {
        slot,
        rect: Rect {
            x: left.round().max(0.0) as usize,
            y: top,
            w: (CARD_WIDTH * scale).round() as usize,
            h: bottom - top,
        },
        scale,
        cooldown,
        cells,
        icon,
    }
}

/// Mean colour of `columns` x `rows` cells of [`CELL`] reference pixels,
/// starting (`x0`, `y0`) reference pixels from the card's top-left corner.
/// Each cell is the mean of four pixels around its centre.
#[allow(clippy::too_many_arguments)]
fn grid(frame: &Frame, left: f64, top: f64, scale: f64, x0: f64, y0: f64, columns: usize, rows: usize) -> Vec<[f32; 3]> {
    let (w, h) = (frame.width() as f64 - 1.0, frame.height() as f64 - 1.0);
    let mut cells = Vec::with_capacity(columns * rows);
    for r in 0..rows {
        for c in 0..columns {
            let cx = x0 + (c as f64 + 0.5) * CELL;
            let cy = y0 + (r as f64 + 0.5) * CELL;
            let mut acc = [0f32; 3];
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let x = (left + (cx + dx) * scale).round().clamp(0.0, w) as usize;
                let y = (top + (cy + dy) * scale).round().clamp(0.0, h) as usize;
                let p = frame.rgb(x, y);
                for i in 0..3 {
                    acc[i] += p[i] as f32 / 4.0;
                }
            }
            cells.push(acc);
        }
    }
    cells
}

/// How alike two sets of cells are, from -1 to 1: the normalised correlation
/// over all channels, so a dimmed copy of a card still matches it. Only
/// cells where `valid` is true count; `None` when too few do.
pub fn correlation(a: &[[f32; 3]], b: &[[f32; 3]], valid: Option<&[bool]>) -> Option<f64> {
    let use_cell = |i: usize| valid.is_none_or(|v| v[i]);
    let (mut n, mut sa, mut sb) = (0usize, 0f64, 0f64);
    for i in 0..a.len().min(b.len()) {
        if use_cell(i) {
            n += 1;
            for c in 0..3 {
                sa += a[i][c] as f64;
                sb += b[i][c] as f64;
            }
        }
    }
    if n < 100 {
        return None;
    }
    let (ma, mb) = (sa / (3 * n) as f64, sb / (3 * n) as f64);
    let (mut ab, mut aa, mut bb) = (0f64, 0f64, 0f64);
    for i in 0..a.len().min(b.len()) {
        if use_cell(i) {
            for c in 0..3 {
                let (x, y) = (a[i][c] as f64 - ma, b[i][c] as f64 - mb);
                ab += x * y;
                aa += x * x;
                bb += y * y;
            }
        }
    }
    let norm = (aa * bb).sqrt();
    (norm > 1e-6).then(|| ab / norm)
}

/// How alike two sets of cells are when one is seen through a tint, as an
/// avatar is under the red panel of a cooldown card: the correlation of each
/// colour channel by itself, averaged, so each channel may be scaled and
/// shifted differently. Only cells where `valid` is true count; `None` when
/// too few do.
pub fn tinted_correlation(a: &[[f32; 3]], b: &[[f32; 3]], valid: &[bool]) -> Option<f64> {
    let cells: Vec<usize> = (0..a.len().min(b.len()).min(valid.len())).filter(|&i| valid[i]).collect();
    if cells.len() < 100 {
        return None;
    }
    let n = cells.len() as f64;
    let mut total = 0.0;
    for c in 0..3 {
        let (ma, mb) = cells.iter().fold((0.0, 0.0), |(x, y), &i| (x + a[i][c] as f64, y + b[i][c] as f64));
        let (ma, mb) = (ma / n, mb / n);
        let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
        for &i in &cells {
            let (x, y) = (a[i][c] as f64 - ma, b[i][c] as f64 - mb);
            ab += x * y;
            aa += x * x;
            bb += y * y;
        }
        let norm = (aa * bb).sqrt();
        if norm > 1e-6 {
            total += ab / norm;
        }
    }
    Some(total / 3.0)
}

/// Correlation of two class icon boxes.
pub fn icon_correlation(a: &[f32], b: &[f32]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let ma = a[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64;
    let mb = b[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64;
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let (x, y) = (a[i] as f64 - ma, b[i] as f64 - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    let norm = (aa * bb).sqrt();
    if norm > 1e-6 {
        ab / norm
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{avatar, layout, screen, Spec, HEIGHT, WIDTH};

    #[test]
    fn finds_cards_from_the_right_edge() {
        let (a, b) = (avatar(1), avatar(2));
        let px = screen(&[Spec::Card(&a, 1), Spec::Hidden, Spec::Card(&b, 2), Spec::Cooldown(&a, 3)]);
        let bar = read_bar(&Frame::packed(WIDTH, HEIGHT, &px).unwrap(), &layout());
        let slots: Vec<usize> = bar.cards.iter().map(|c| c.slot).collect();
        assert_eq!(slots, vec![0, 1, 3]);
        assert_eq!(bar.packed(), 2);
        let cooldown: Vec<bool> = bar.cards.iter().map(|c| c.cooldown).collect();
        assert_eq!(cooldown, vec![true, false, false]);
        let first = &bar.cards[0];
        assert!((first.scale - 1.0).abs() < 0.01, "scale {}", first.scale);
        assert_eq!((first.rect.x, first.rect.y, first.rect.w), (1760, 913, 160));
    }

    /// Paints something like a mouse pointer over the two boxes of the
    /// card `slot` places from the right edge.
    fn cover_boxes(px: &mut [u8], slot: usize) {
        let left = WIDTH - 160 * (slot + 1);
        for y in HEIGHT - 167 - 8..HEIGHT - 167 + 46 {
            for x in left + 30..left + 130 {
                px[(y * WIDTH + x) * 4..][..3].copy_from_slice(&[236, 236, 240]);
            }
        }
    }

    #[test]
    fn a_card_at_the_end_with_its_boxes_covered_is_kept() {
        let (a, b, c) = (avatar(1), avatar(2), avatar(3));
        for leftmost in [Spec::Card(&a, 1), Spec::Cooldown(&a, 1)] {
            let cards = [leftmost, Spec::Card(&b, 2), Spec::Card(&c, 3)];
            let clean = screen(&cards);
            let seen = read_bar(&Frame::packed(WIDTH, HEIGHT, &clean).unwrap(), &layout()).cards;
            assert_eq!(seen.len(), 3);

            let mut covered = screen(&cards);
            cover_boxes(&mut covered, 2);
            let frame = Frame::packed(WIDTH, HEIGHT, &covered).unwrap();
            let mut bar = read_bar(&frame, &layout());
            assert_eq!(bar.cards.len(), 2, "the covered card isn't found by its boxes");
            keep_hidden(&frame, &mut bar, &seen);
            assert_eq!(bar.cards.iter().map(|c| c.slot).collect::<Vec<_>>(), vec![0, 1, 2]);
            assert_eq!(bar.cards[2].cooldown, seen[2].cooldown);
        }
    }

    #[test]
    fn a_card_that_left_or_changed_is_not_kept() {
        let (a, b, c, other) = (avatar(1), avatar(2), avatar(3), avatar(4));
        let seen =
            read_bar(&Frame::packed(WIDTH, HEIGHT, &screen(&[Spec::Card(&a, 1), Spec::Card(&b, 2), Spec::Card(&c, 3)])).unwrap(), &layout())
                .cards;
        // The leftmost card is gone.
        let gone = screen(&[Spec::Card(&b, 2), Spec::Card(&c, 3)]);
        let frame = Frame::packed(WIDTH, HEIGHT, &gone).unwrap();
        let mut bar = read_bar(&frame, &layout());
        keep_hidden(&frame, &mut bar, &seen);
        assert_eq!(bar.cards.len(), 2);
        // Another card is in its place, its boxes covered.
        let mut swapped = screen(&[Spec::Card(&other, 1), Spec::Card(&b, 2), Spec::Card(&c, 3)]);
        cover_boxes(&mut swapped, 2);
        let frame = Frame::packed(WIDTH, HEIGHT, &swapped).unwrap();
        let mut bar = read_bar(&frame, &layout());
        keep_hidden(&frame, &mut bar, &seen);
        assert_eq!(bar.cards.len(), 2);
        // A card covered in the middle leaves a gap, and stays one.
        let mut middle = screen(&[Spec::Card(&a, 1), Spec::Card(&b, 2), Spec::Card(&c, 3)]);
        cover_boxes(&mut middle, 1);
        let frame = Frame::packed(WIDTH, HEIGHT, &middle).unwrap();
        let mut bar = read_bar(&frame, &layout());
        keep_hidden(&frame, &mut bar, &seen);
        assert_eq!(bar.cards.iter().map(|c| c.slot).collect::<Vec<_>>(), vec![0, 2]);
    }

    #[test]
    fn an_empty_screen_has_no_cards() {
        let px = screen(&[]);
        assert!(read_bar(&Frame::packed(WIDTH, HEIGHT, &px).unwrap(), &layout()).cards.is_empty());
    }

    #[test]
    fn the_same_card_matches_itself_and_not_others() {
        let (a, b) = (avatar(1), avatar(2));
        let px = screen(&[Spec::Card(&a, 1), Spec::Card(&b, 2), Spec::Card(&a, 1)]);
        let bar = read_bar(&Frame::packed(WIDTH, HEIGHT, &px).unwrap(), &layout());
        let [a1, b1, a2] = [&bar.cards[0], &bar.cards[1], &bar.cards[2]];
        assert!(correlation(&a1.cells, &a2.cells, None).unwrap() > 0.99);
        assert!(correlation(&a1.cells, &b1.cells, None).unwrap() < 0.5);
        assert!(icon_correlation(&a1.icon, &a2.icon) > 0.99);
        assert!(icon_correlation(&a1.icon, &b1.icon) < 0.6);
    }
}
