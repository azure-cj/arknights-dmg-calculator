//! The bars under each operator on the field: health on top, and the skill
//! bar right below it.
//!
//! The health bar is light blue. The skill bar is yellow-green while it
//! fills up and orange while the skill runs, when it drains instead. Both
//! are the same size wherever the operator stands, and start at the same
//! place on the left. Enemy health bars are red or orange and have nothing
//! blue above them, so they aren't picked up.

use crate::cards::CARD_HEIGHT;
use crate::frame::{Frame, Rect};
use crate::hud::Layout;

/// Width of both bars on a 1920x1080 screen.
pub const BAR_WIDTH: f64 = 112.0;
/// Height of each bar on a 1920x1080 screen.
pub const BAR_HEIGHT: f64 = 6.0;

/// The HUD along the top (enemy count, life points) on a 1920x1080 screen;
/// no operator's bars reach that high.
const TOP_HUD: f64 = 70.0;

/// What an operator's skill bar shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SkillBar {
    /// Filling up, or full and waiting to be used; how full it is, 0-1.
    /// Operators with no skill show as empty.
    Charging(f64),
    /// The skill is running; how much of it is left, 0-1.
    Active(f64),
    /// Something is over it, or there is no skill bar at all.
    Unclear,
}

/// The bars under one operator (or summon).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldBar {
    /// Left end of the bars.
    pub x: usize,
    /// Top row of the health bar.
    pub y: usize,
    /// How full the health bar is, 0-1.
    pub health: f64,
    pub skill: SkillBar,
}

fn is_health(p: [u8; 3]) -> bool {
    let [r, g, b] = p.map(|v| v as i32);
    b >= 190 && g >= 150 && (70..=175).contains(&r) && b - r >= 60 && g - r >= 40
}

/// Skill bar colours: `Some(true)` for the orange of a running skill,
/// `Some(false)` for the yellow-green of a charging one.
fn skill_colour(p: [u8; 3]) -> Option<bool> {
    let [r, g, b] = p.map(|v| v as i32);
    if r < 120 || g < 120 || b > 125 || r.max(g) - b < 60 {
        return None;
    }
    if r - g >= 20 {
        (r >= 170 && r - b >= 100).then_some(true)
    } else {
        Some(false)
    }
}

/// Finds the bars of every operator on the field, top to bottom.
///
/// A health bar is found by its top edge: a straight row of light blue with
/// something else right above it, light blue for a few rows below, and
/// something else again where the skill bar is. That holds for the bar and
/// not for the sky, ice or effects of the same colour around it.
pub fn read_bars(frame: &Frame, layout: &Layout) -> Vec<FieldBar> {
    find_bars(frame, layout, false)
}

/// The same, looking at every row for top edges. Much slower; here to check
/// the quick way against.
#[cfg(test)]
fn read_bars_every_row(frame: &Frame, layout: &Layout) -> Vec<FieldBar> {
    find_bars(frame, layout, true)
}

fn find_bars(frame: &Frame, layout: &Layout, every_row: bool) -> Vec<FieldBar> {
    let (g, s) = (layout.game, layout.scale);
    let (width, height) = (BAR_WIDTH * s, BAR_HEIGHT * s);
    // Rows from the top that must be light blue (the bar's lower rows are
    // duller), and a row inside the skill bar that must not be.
    let inner = ((0.5 * height).round() as usize).max(2);
    let under = (1.3 * height).round() as usize;
    let top = (g.y + (TOP_HUD * s).round() as usize).max(1);
    let bottom = (g.y + g.h).saturating_sub((CARD_HEIGHT * s).round() as usize);
    if bottom <= top + under {
        return Vec::new();
    }
    let health = |x: usize, y: usize| is_health(frame.rgb(x, y));
    let on_edge = |x: usize, y: usize| {
        health(x, y) && !health(x, y - 1) && (1..inner).all(|d| health(x, y + d)) && !health(x, y + under)
    };

    // Rows that hold a top edge. A bar is light blue for `inner` rows from
    // its top edge, so looking at every `inner`th row misses none: from each
    // light blue pixel found, the edge is at most `inner - 1` rows up.
    let mut edge_rows = vec![every_row; bottom - under - top];
    let quick_rows = if every_row { 0 } else { (bottom - under + inner - 1).min(frame.height()) };
    for y in (top..quick_rows).step_by(inner) {
        let row = frame.row(y);
        for x in g.x..g.x + g.w {
            let p = &row[x * 4..x * 4 + 3];
            if p[2] < 190 || !is_health([p[0], p[1], p[2]]) {
                continue;
            }
            let mut edge = y;
            while edge > top && y - edge < inner - 1 && health(x, edge - 1) {
                edge -= 1;
            }
            if edge < bottom - under && !edge_rows[edge - top] && on_edge(x, edge) {
                edge_rows[edge - top] = true;
            }
        }
    }

    // Pieces of top edge, row by row: (row, first column, one past the last).
    let mut pieces: Vec<(usize, usize, usize)> = Vec::new();
    for y in (top..bottom - under).filter(|&y| edge_rows[y - top]) {
        let mut start = None;
        for x in g.x..=g.x + g.w {
            let edge = x < g.x + g.w && on_edge(x, y);
            match (edge, start) {
                (true, None) => start = Some(x),
                (false, Some(x0)) => {
                    if x - x0 >= 3 {
                        pieces.push((y, x0, x));
                    }
                    start = None;
                }
                _ => {}
            }
        }
    }

    // Pieces on the same row (or one off, where the video blurs the edge)
    // within a bar's width of each other are one bar with something over
    // part of it. The HUD size can read a few percent small, so a bar may
    // be a little wider than it says.
    let limit = width * 1.05 + 3.0;
    pieces.sort_by_key(|&(y, x0, _)| (x0, y));
    let mut used = vec![false; pieces.len()];
    let mut bars = Vec::new();
    for i in 0..pieces.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let (y, x0, first_end) = pieces[i];
        let rest = (i + 1..pieces.len()).filter(|&j| {
            let (py, _, px1) = pieces[j];
            !used[j] && py.abs_diff(y) <= 1 && (px1 - x0) as f64 <= limit
        });
        let mut group: Vec<usize> = std::iter::once(i).chain(rest).collect();
        // How much of the stretch from the first piece's start to the last
        // one's end the pieces cover.
        let measure = |group: &[usize]| {
            let (mut x1, mut covered) = (x0, 0);
            for &j in group {
                let (_, px0, px1) = pieces[j];
                covered += px1.saturating_sub(px0.max(x1));
                x1 = x1.max(px1);
            }
            (x1 - x0, covered)
        };
        let is_bar = |(span, covered): (usize, usize)| {
            covered as f64 >= (0.07 * width).max(6.0) && covered * 10 >= span * 6 && span as f64 <= limit
        };
        // A first piece that is shorter than the gap after it doesn't go
        // with what follows: one of the two is a scrap of something else.
        // Nor do pieces that are too patchy together. Either way the first
        // piece may still be a bar by itself, and the others stay free to
        // be one.
        let apart = group.get(1).is_some_and(|&next| first_end - x0 < pieces[next].1.saturating_sub(first_end));
        if apart || !is_bar(measure(&group)) {
            group.truncate(1);
        }
        let (span, covered) = measure(&group);
        if !is_bar((span, covered)) {
            continue;
        }
        for &j in &group {
            used[j] = true;
        }
        bars.push(FieldBar {
            x: x0,
            y,
            health: (span as f64 / width).min(1.0),
            skill: skill_bar(frame, x0, y, width, height, g),
        });
    }
    bars.sort_by_key(|b| (b.y, b.x));
    bars
}

/// Reads the skill bar under the health bar whose top-left corner is at
/// (`x`, `y`).
fn skill_bar(frame: &Frame, x: usize, y: usize, width: f64, height: f64, game: Rect) -> SkillBar {
    // Rows well inside the skill bar, clear of the health bar above and the
    // dark edge below.
    let (y0, y1) = ((y as f64 + 1.3 * height).round() as usize, (y as f64 + 1.8 * height).round() as usize);
    let y1 = y1.max(y0 + 1);
    let columns = (width.round() as usize).min((game.x + game.w).saturating_sub(x));
    if y1 > game.y + game.h || columns < 8 {
        return SkillBar::Unclear;
    }
    // Each column: orange, green, dark (the empty part) or something else.
    #[derive(Clone, Copy, PartialEq)]
    enum Column {
        Active,
        Charging,
        Empty,
        Other,
    }
    let column = |c: usize| {
        let (mut active, mut charging, mut dark) = (0, 0, 0);
        for row in y0..y1 {
            match skill_colour(frame.rgb(x + c, row)) {
                Some(true) => active += 1,
                Some(false) => charging += 1,
                None if frame.luma(x + c, row) <= 110 => dark += 1,
                None => {}
            }
        }
        let rows = y1 - y0;
        if active * 2 > rows {
            Column::Active
        } else if charging * 2 > rows {
            Column::Charging
        } else if dark * 2 > rows {
            Column::Empty
        } else {
            Column::Other
        }
    };
    let cols: Vec<Column> = (0..columns).map(column).collect();
    // The filled part runs from the left end; small breaks (ammo marks,
    // sparks) don't end it.
    let filled = |c: Column| c == Column::Active || c == Column::Charging;
    let mut end = 0;
    let mut gap = 0;
    for (i, &c) in cols.iter().enumerate() {
        if filled(c) {
            end = i + 1;
            gap = 0;
        } else {
            gap += 1;
            if gap > 4 {
                break;
            }
        }
    }
    if end == 0 {
        // Nothing filled at the left end. The bar is empty if its track
        // shows and nothing is filled further along either; otherwise
        // something covers its left end.
        let empty = cols.iter().filter(|&&c| c == Column::Empty).count();
        let further = cols.iter().filter(|&&c| filled(c)).count();
        return if further < 3 && empty * 10 >= cols.len() * 7 { SkillBar::Charging(0.0) } else { SkillBar::Unclear };
    }
    // Past the filled part the empty track should show. If it doesn't,
    // something covers the bar and the filled part may be longer than it
    // looks.
    let rest = &cols[end..];
    if rest.len() >= 6 && rest.iter().filter(|&&c| c == Column::Empty).count() * 10 < rest.len() * 7 {
        return SkillBar::Unclear;
    }
    let active = cols[..end].iter().filter(|&&c| c == Column::Active).count();
    let charging = cols[..end].iter().filter(|&&c| c == Column::Charging).count();
    let fill = (end as f64 / width).min(1.0);
    if active >= 3 * charging.max(1) {
        SkillBar::Active(fill)
    } else if charging >= 3 * active.max(1) {
        SkillBar::Charging(fill)
    } else {
        SkillBar::Unclear
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{draw_bars, layout, screen, HEIGHT, WIDTH};

    fn read(px: &[u8]) -> Vec<FieldBar> {
        read_bars(&Frame::packed(WIDTH, HEIGHT, px).unwrap(), &layout())
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 0.03
    }

    #[test]
    fn reads_health_and_skill_bars() {
        let mut px = screen(&[]);
        draw_bars(&mut px, 400, 300, 1.0, (false, 0.5));
        draw_bars(&mut px, 900, 620, 0.6, (true, 0.75));
        let bars = read(&px);
        assert_eq!(bars.len(), 2, "{bars:?}");
        assert_eq!((bars[0].x, bars[0].y), (400, 300));
        assert!(close(bars[0].health, 1.0));
        assert!(matches!(bars[0].skill, SkillBar::Charging(f) if close(f, 0.5)), "{:?}", bars[0].skill);
        assert_eq!((bars[1].x, bars[1].y), (900, 620));
        assert!(close(bars[1].health, 0.6));
        assert!(matches!(bars[1].skill, SkillBar::Active(f) if close(f, 0.75)), "{:?}", bars[1].skill);
    }

    #[test]
    fn looking_at_every_third_row_finds_the_same_bars() {
        // Bars starting on rows that fall differently between the rows
        // looked at, and scenery that isn't a bar.
        let mut px = screen(&[]);
        for (i, y) in [200, 301, 402, 503, 604, 705].into_iter().enumerate() {
            draw_bars(&mut px, 150 + 250 * i, y, 1.0 - 0.1 * i as f64, (i % 2 == 0, 0.2 * i as f64));
        }
        for y in 150..260 {
            for x in 1500..1700 {
                px[(y * WIDTH + x) * 4..][..3].copy_from_slice(&[108, 204, 240]);
            }
        }
        let frame = Frame::packed(WIDTH, HEIGHT, &px).unwrap();
        let quick = read_bars(&frame, &layout());
        assert_eq!(quick.len(), 6, "{quick:?}");
        assert_eq!(quick, read_bars_every_row(&frame, &layout()));
    }

    #[test]
    fn an_empty_skill_bar_is_charging_from_nothing() {
        let mut px = screen(&[]);
        draw_bars(&mut px, 400, 300, 1.0, (false, 0.0));
        assert_eq!(read(&px)[0].skill, SkillBar::Charging(0.0));
    }

    #[test]
    fn a_skill_bar_with_something_over_it_is_unclear() {
        let mut px = screen(&[]);
        draw_bars(&mut px, 400, 300, 1.0, (false, 0.3));
        // Something bright over the right half of the skill bar.
        for y in 306..312 {
            for x in 460..512 {
                px[(y * WIDTH + x) * 4..][..3].copy_from_slice(&[230, 230, 235]);
            }
        }
        assert_eq!(read(&px)[0].skill, SkillBar::Unclear);
    }

    #[test]
    fn a_health_bar_with_its_middle_hidden_is_still_one_bar() {
        let mut px = screen(&[]);
        draw_bars(&mut px, 400, 300, 1.0, (false, 0.5));
        for y in 296..306 {
            for x in 440..456 {
                px[(y * WIDTH + x) * 4..][..3].copy_from_slice(&[200, 60, 60]);
            }
        }
        let bars = read(&px);
        assert_eq!(bars.len(), 1, "{bars:?}");
        assert_eq!(bars[0].x, 400);
        assert!(close(bars[0].health, 1.0));
    }

    /// Paints a block of one colour.
    fn fill(px: &mut [u8], x0: usize, y0: usize, w: usize, h: usize, rgb: [u8; 3]) {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                px[(y * WIDTH + x) * 4..][..3].copy_from_slice(&rgb);
            }
        }
    }

    const BLUE: [u8; 3] = [108, 204, 240];

    #[test]
    fn a_hud_size_read_a_little_small_still_finds_full_bars() {
        // The pause icon measuring a row and a half short of its 39.
        let small = Layout { scale: 37.5 / 39.0, ..layout() };
        let mut px = screen(&[]);
        draw_bars(&mut px, 400, 300, 1.0, (false, 0.5));
        // On a second bar the top edge sits a row lower along its right half.
        draw_bars(&mut px, 900, 620, 1.0, (true, 0.75));
        fill(&mut px, 950, 620, 62, 1, [14, 16, 20]);
        let bars = read_bars(&Frame::packed(WIDTH, HEIGHT, &px).unwrap(), &small);
        assert_eq!(bars.len(), 2, "{bars:?}");
        assert_eq!((bars[0].x, bars[0].health), (400, 1.0));
        assert!(matches!(bars[0].skill, SkillBar::Charging(f) if (f - 0.5).abs() < 0.05), "{:?}", bars[0].skill);
        assert_eq!((bars[1].x, bars[1].health), (900, 1.0));
        assert!(matches!(bars[1].skill, SkillBar::Active(f) if (f - 0.75).abs() < 0.05), "{:?}", bars[1].skill);
    }

    #[test]
    fn a_scrap_beside_a_damaged_bar_is_not_its_left_end() {
        let mut px = screen(&[]);
        // 60 px left of a bar at 45% health, and 20 px left of one at 70%.
        draw_bars(&mut px, 400, 300, 0.45, (false, 0.5));
        fill(&mut px, 340, 300, 5, 6, BLUE);
        draw_bars(&mut px, 900, 620, 0.7, (false, 0.5));
        fill(&mut px, 880, 620, 5, 6, BLUE);
        let bars = read(&px);
        assert_eq!(bars.len(), 2, "{bars:?}");
        assert_eq!(bars[0].x, 400);
        assert!(close(bars[0].health, 0.45));
        assert_eq!(bars[1].x, 900);
        assert!(close(bars[1].health, 0.7));
        assert!(matches!(bars[1].skill, SkillBar::Charging(f) if close(f, 0.5)), "{:?}", bars[1].skill);
    }

    #[test]
    fn scraps_that_dont_make_a_bar_dont_take_a_real_one_with_them() {
        let mut px = screen(&[]);
        // Two scraps to the left of a bar at about a quarter health: with
        // them it would be too patchy to be a bar, but it is one by itself.
        draw_bars(&mut px, 420, 300, 0.27, (false, 0.5));
        fill(&mut px, 340, 300, 20, 6, BLUE);
        fill(&mut px, 375, 300, 5, 6, BLUE);
        let bars = read(&px);
        // The bar is found where it is. The longer scrap may pass for a
        // very short bar of its own; it doesn't reach into the real one.
        let real: Vec<&FieldBar> = bars.iter().filter(|b| b.x == 420).collect();
        assert_eq!(real.len(), 1, "{bars:?}");
        assert!(close(real[0].health, 0.27));
        assert!(matches!(real[0].skill, SkillBar::Charging(f) if close(f, 0.5)), "{:?}", real[0].skill);
        assert!(bars.iter().all(|b| b.x == 420 || b.health < 0.2), "{bars:?}");
    }

    #[test]
    fn a_speck_right_of_a_damaged_bar_doesnt_cost_the_bar() {
        let mut px = screen(&[]);
        // A speck two pixels past the right end of the bars of an operator
        // at about a quarter health, and one past those of one at 55%.
        draw_bars(&mut px, 400, 300, 0.27, (true, 0.5));
        fill(&mut px, 514, 300, 6, 6, BLUE);
        draw_bars(&mut px, 900, 620, 0.55, (false, 0.5));
        fill(&mut px, 1014, 620, 6, 6, BLUE);
        let bars = read(&px);
        assert_eq!(bars.len(), 2, "{bars:?}");
        assert_eq!(bars[0].x, 400);
        assert!(close(bars[0].health, 0.27));
        assert!(matches!(bars[0].skill, SkillBar::Active(f) if close(f, 0.5)), "{:?}", bars[0].skill);
        assert_eq!(bars[1].x, 900);
        assert!(close(bars[1].health, 0.55));
    }

    #[test]
    fn a_skill_bar_with_its_left_end_covered_is_unclear() {
        let mut px = screen(&[]);
        // A quarter of the skill left, with something bright over the
        // first few columns of the skill bar only.
        draw_bars(&mut px, 400, 300, 1.0, (true, 0.25));
        fill(&mut px, 400, 306, 6, 6, [230, 230, 235]);
        // Most of the skill left, with something dark over the left half.
        draw_bars(&mut px, 900, 620, 1.0, (true, 0.8));
        fill(&mut px, 900, 626, 60, 6, [14, 16, 20]);
        let bars = read(&px);
        assert_eq!(bars.len(), 2, "{bars:?}");
        assert_eq!(bars[0].skill, SkillBar::Unclear);
        assert_eq!(bars[1].skill, SkillBar::Unclear);
    }

    #[test]
    fn other_things_of_the_same_colour_are_not_bars() {
        let mut px = screen(&[]);
        let blue = [108, 204, 240];
        let mut fill = |x0: usize, y0: usize, w: usize, h: usize| {
            for y in y0..y0 + h {
                for x in x0..x0 + w {
                    px[(y * WIDTH + x) * 4..][..3].copy_from_slice(&blue);
                }
            }
        };
        fill(300, 200, 200, 80); // a patch of sky or ice
        fill(700, 400, 112, 2); // a thin line
        fill(1000, 500, 4, 6); // a speck
        // The enemy's health bar: red, with nothing blue above it.
        for y in 600..606 {
            for x in 1200..1312 {
                px[(y * WIDTH + x) * 4..][..3].copy_from_slice(&[228, 60, 40]);
            }
        }
        assert!(read(&px).is_empty(), "{:?}", read(&px));
    }
}
