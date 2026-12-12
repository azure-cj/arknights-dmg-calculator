//! Drawn battle screens for tests: the HUD from simple shapes, a deploy bar
//! of cards with made-up avatars and class icons, and operators' bars on the
//! field. Cards and bars are drawn for a 1920x1080 screen.

use crate::cards::{CARD_HEIGHT, CARD_WIDTH};
use crate::frame::{Frame, Rect};
use crate::hud::{Layout, Speed};
use crate::squad::Squad;

pub const WIDTH: usize = 1920;
pub const HEIGHT: usize = 1080;
/// Avatar size, as on the wiki.
pub const AVATAR: usize = 180;

const BACKGROUND: [u8; 3] = [30, 34, 40];

/// A made-up avatar: smooth colour waves, different for each seed.
pub fn avatar(seed: u32) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(12_345);
    let mut next = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f64 / (1u32 << 24) as f64
    };
    // Three waves per channel: x and y frequency, phase, strength.
    let waves: Vec<[f64; 4]> =
        (0..9).map(|_| [next() * 0.08 + 0.02, next() * 0.08 + 0.02, next() * 6.3, next() * 30.0 + 15.0]).collect();
    let mut rgba = vec![255u8; AVATAR * AVATAR * 4];
    for y in 0..AVATAR {
        for x in 0..AVATAR {
            for ch in 0..3 {
                let v: f64 = 128.0
                    + waves[ch * 3..ch * 3 + 3]
                        .iter()
                        .map(|w| w[3] * (w[0] * x as f64 + w[1] * y as f64 + w[2]).sin())
                        .sum::<f64>();
                rgba[(y * AVATAR + x) * 4 + ch] = v.clamp(0.0, 255.0) as u8;
            }
        }
    }
    rgba
}

/// A squad of members with one avatar each.
pub fn squad(members: &[(&str, &[u8])]) -> Squad {
    let mut squad = Squad::new();
    for (id, pixels) in members {
        squad.add(*id, &[Frame::packed(AVATAR, AVATAR, pixels).unwrap()]);
    }
    squad
}

/// The layout of the drawn screen.
pub fn layout() -> Layout {
    let bar = Rect { x: 0, y: 0, w: 1, h: 1 };
    Layout { game: Rect { x: 0, y: 0, w: WIDTH, h: HEIGHT }, bars: [bar, bar], scale: 1.0 }
}

/// One card in the bar.
pub enum Spec<'a> {
    /// An operator, summon or device: its avatar and class icon.
    Card(&'a [u8], u8),
    /// Like `Card`, with a dark band over most of the avatar, as subtitles
    /// over a recording do.
    Covered(&'a [u8], u8),
    /// Waiting to be redeployed: the avatar under the red panel with its
    /// ring and countdown, and the class icon.
    Cooldown(&'a [u8], u8),
    /// Not drawn, as if something hid it completely.
    Hidden,
}

/// A screen with the given cards, left to right, packed against its right
/// edge.
pub fn screen(cards: &[Spec]) -> Vec<u8> {
    let mut px: Vec<u8> = BACKGROUND.iter().copied().chain([255]).cycle().take(WIDTH * HEIGHT * 4).collect();
    draw_cards(&mut px, cards);
    px
}

/// Draws the cards, left to right, packed against the right edge of a
/// 1920x1080 screen.
pub fn draw_cards(px: &mut [u8], cards: &[Spec]) {
    let n = cards.len();
    for (i, spec) in cards.iter().enumerate() {
        let slot = n - 1 - i;
        let left = WIDTH - CARD_WIDTH as usize * (slot + 1);
        draw_card(px, left, HEIGHT - CARD_HEIGHT as usize, spec);
    }
}

/// Draws an operator's bars with the health bar's top-left corner at
/// (`x`, `y`): `health` of the health bar filled, and the skill bar either
/// charging (`false`) or running (`true`) with that much of it filled.
pub fn draw_bars(px: &mut [u8], x: usize, y: usize, health: f64, skill: (bool, f64)) {
    let (width, height) = (crate::field::BAR_WIDTH as usize, crate::field::BAR_HEIGHT as usize);
    let dark = [14, 16, 20];
    // A dark edge all around, and the empty part of both bars.
    for row in y - 1..=y + 2 * height {
        for col in x - 1..=x + width {
            put(px, col, row, dark);
        }
    }
    let filled = |part: f64| (part * width as f64).round() as usize;
    for row in 0..height {
        // The health bar's lower rows are duller.
        let blue = if row < 4 { [108, 204, 240] } else { [122, 205, 222] };
        for col in 0..filled(health) {
            put(px, x + col, y + row, blue);
        }
        let colour = if skill.0 { [232, 152, 12] } else { [150, 184, 60] };
        for col in 0..filled(skill.1) {
            put(px, x + col, y + height + row, colour);
        }
    }
}

fn put(px: &mut [u8], x: usize, y: usize, rgb: [u8; 3]) {
    let i = (y * WIDTH + x) * 4;
    px[i..i + 3].copy_from_slice(&rgb);
}

fn draw_card(px: &mut [u8], left: usize, top: usize, spec: &Spec) {
    let (w, h) = (CARD_WIDTH as usize, CARD_HEIGHT as usize);
    let class = match *spec {
        Spec::Card(_, c) | Spec::Covered(_, c) | Spec::Cooldown(_, c) => c,
        Spec::Hidden => return,
    };
    for y in 0..h {
        for x in 0..w {
            let rgb = match *spec {
                Spec::Covered(_, _) if (60..140).contains(&y) => [12, 12, 12],
                Spec::Card(a, _) | Spec::Covered(a, _) => avatar_pixel(a, x, y),
                Spec::Cooldown(a, _) => cooldown_pixel(avatar_pixel(a, x, y), x, y),
                Spec::Hidden => unreachable!(),
            };
            put(px, left + x, top + y, rgb);
        }
    }
    // The coloured line along the top.
    for y in 0..3 {
        for x in 0..w {
            put(px, left + x, top + y, [90, 200, 230]);
        }
    }
    // The light class box with its icon, and the dark cost box with a digit.
    for y in 3..40 {
        for x in 40..80 {
            let dark = icon(class, x - 40, y - 3);
            put(px, left + x, top + y, if dark { [40, 40, 40] } else { [225, 225, 225] });
        }
        for x in 80..121 {
            let digit = (96..108).contains(&x) && (10..33).contains(&y);
            put(px, left + x, top + y, if digit { [240, 240, 240] } else { [22, 22, 26] });
        }
    }
}

/// A cooldown card's pixel: the avatar seen faintly through a red panel,
/// under a white ring with the countdown in its middle.
fn cooldown_pixel([r, g, b]: [u8; 3], x: usize, y: usize) -> [u8; 3] {
    let (dx, dy) = (x as f64 - 80.0, y as f64 - 96.0);
    let from_centre = (dx * dx + dy * dy).sqrt();
    let ring = (36.0..40.0).contains(&from_centre);
    let digits = dx.abs() < 20.0 && dy.abs() < 9.0;
    if ring || digits {
        return [238, 226, 222];
    }
    [100 + (r as f64 * 0.18) as u8, 26 + (g as f64 * 0.11) as u8, 22 + (b as f64 * 0.09) as u8]
}

/// The avatar as a card shows it: scaled to the card's width, with its
/// corner a little up and left of the card's.
fn avatar_pixel(avatar: &[u8], x: usize, y: usize) -> [u8; 3] {
    let zoom = AVATAR as f64 / CARD_WIDTH;
    let (u, v) = (((x as f64 + 2.0) * zoom) as usize, ((y as f64 + 1.0) * zoom) as usize);
    if u >= AVATAR || v >= AVATAR {
        return BACKGROUND;
    }
    let i = (v * AVATAR + u) * 4;
    [avatar[i], avatar[i + 1], avatar[i + 2]]
}

/// A class icon: dark blocks in a 4x4 grid inside the class box, a different
/// set for each class, clear of the box's right edge.
fn icon(class: u8, x: usize, y: usize) -> bool {
    if !(6..30).contains(&x) || !(6..30).contains(&y) {
        return false;
    }
    let bit = (y - 6) / 6 * 4 + (x - 6) / 6;
    let pattern = (class as u32 + 1).wrapping_mul(0x9E37_79B9) >> 8;
    pattern >> bit & 1 == 1
}

pub const WHITE_PX: [u8; 3] = [245, 245, 245];

/// A game screen inside a frame, with optional black bars around it. The HUD
/// is drawn from simple shapes at the sizes measured on a 1920x1080 screen,
/// then scaled and placed like a real screen would.
pub struct Screen {
    pub w: usize,
    pub h: usize,
    pub game: Rect,
    pub scale: f64,
    pub buf: Vec<u8>,
}

impl Screen {
    pub fn new(w: usize, h: usize, game: Rect) -> Self {
        let mut buf = vec![0u8; w * h * 4];
        for y in game.y..game.y + game.h {
            for x in game.x..game.x + game.w {
                buf[(y * w + x) * 4..][..3].copy_from_slice(&[38, 42, 48]);
            }
        }
        // HUD size follows the smaller of the width and height ratios.
        let scale = (game.w as f64 / 1920.0).min(game.h as f64 / 1080.0);
        Self { w, h, game, scale, buf }
    }

    pub fn frame(&self) -> Frame<'_> {
        Frame::packed(self.w, self.h, &self.buf).unwrap()
    }

    /// Paints the pixels whose reference position (x from the right
    /// edge's 1920, y from the top) satisfies `inside`.
    pub fn paint(&mut self, bbox: (f64, f64, f64, f64), rgb: [u8; 3], inside: impl Fn(f64, f64) -> bool) {
        let (x0, y0, x1, y1) = bbox;
        let g = self.game;
        let to_px = |rx: f64, ry: f64| ((g.x + g.w) as f64 - (1920.0 - rx) * self.scale, g.y as f64 + ry * self.scale);
        let (px0, py0) = to_px(x0, y0);
        let (px1, py1) = to_px(x1, y1);
        for py in py0.floor() as usize..py1.ceil() as usize {
            for px in px0.floor() as usize..px1.ceil() as usize {
                let rx = 1920.0 - ((g.x + g.w) as f64 - (px as f64 + 0.5)) / self.scale;
                let ry = (py as f64 + 0.5 - g.y as f64) / self.scale;
                if rx >= x0 && rx < x1 && ry >= y0 && ry < y1 && inside(rx, ry) {
                    self.buf[(py * self.w + px) * 4..][..3].copy_from_slice(&rgb);
                }
            }
        }
    }

    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, rgb: [u8; 3]) {
        self.paint((x, y, x + w, y + h), rgb, |_, _| true);
    }

    /// A triangle pointing right.
    pub fn play(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.paint((x, y, x + w, y + h), WHITE_PX, |rx, ry| {
            let half = h / 2.0 * (1.0 - (rx - x) / w);
            (ry - (y + h / 2.0)).abs() <= half
        });
    }

    pub fn stroke(&mut self, a: (f64, f64), b: (f64, f64), width: f64) {
        let bbox = (a.0.min(b.0) - width, a.1.min(b.1) - width, a.0.max(b.0) + width, a.1.max(b.1) + width);
        self.paint(bbox, WHITE_PX, |x, y| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
            ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() <= width / 2.0
        });
    }

    pub fn pause_bars(&mut self, rgb: [u8; 3]) {
        self.rect(1796.0, 53.0, 25.0, 39.0, rgb);
        self.rect(1825.0, 53.0, 24.0, 39.0, rgb);
    }

    pub fn letter_x(&mut self) {
        self.stroke((1675.0, 42.0), (1703.0, 71.0), 6.0);
        self.stroke((1703.0, 42.0), (1675.0, 71.0), 6.0);
    }

    pub fn speed(&mut self, speed: Speed) {
        self.letter_x();
        match speed {
            Speed::X1 => {
                self.rect(1652.0, 41.0, 9.0, 33.0, WHITE_PX);
                self.rect(1645.0, 41.0, 8.0, 7.0, WHITE_PX);
                self.play(1667.0, 83.0, 26.0, 22.0);
            }
            Speed::X2 => {
                self.rect(1642.0, 39.0, 27.0, 6.0, WHITE_PX);
                self.stroke((1666.0, 43.0), (1645.0, 70.0), 6.0);
                self.rect(1642.0, 67.0, 27.0, 6.0, WHITE_PX);
                self.play(1657.0, 82.0, 22.0, 22.0);
                self.play(1679.0, 82.0, 22.0, 22.0);
            }
        }
    }
}

pub fn full_hd() -> Screen {
    Screen::new(1920, 1080, Rect { x: 0, y: 0, w: 1920, h: 1080 })
}

/// What the buttons in the top-right corner of a drawn screen show.
#[derive(Clone, Copy)]
pub enum Hud {
    /// "1X" and the pause bars: normal play.
    Running,
    /// The arrows without a speed: an operator is selected or being placed.
    Selecting,
    /// No buttons at all: menus, loading, results.
    Away,
}

/// A unit's bars on the field: x, y, skill running, how full the skill bar
/// is.
pub type Bars = (usize, usize, bool, f64);

/// A whole 1920x1080 battle screen: the buttons, the cards left to right,
/// and the bars of units on the field at full health.
pub fn battle_screen(hud: Hud, cards: &[Spec], bars: &[Bars]) -> Vec<u8> {
    let mut screen = full_hd();
    match hud {
        Hud::Running => {
            screen.pause_bars(WHITE_PX);
            screen.speed(Speed::X1);
        }
        Hud::Selecting => {
            screen.pause_bars(WHITE_PX);
            screen.play(1647.0, 61.0, 22.0, 22.0);
            screen.play(1669.0, 61.0, 22.0, 22.0);
        }
        Hud::Away => {}
    }
    draw_cards(&mut screen.buf, cards);
    for &(x, y, running, fill) in bars {
        draw_bars(&mut screen.buf, x, y, 1.0, (running, fill));
    }
    screen.buf
}
