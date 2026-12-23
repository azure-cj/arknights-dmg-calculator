//! The operators in the squad, and telling which of them a card shows.
//!
//! A card's picture is the operator's square avatar (the one the app shows,
//! from the wiki) scaled to the card's width, so an avatar can be laid over
//! a card's cells directly. Skins have their own avatars: a card showing a
//! skin is only recognised if that skin's avatar was added.
//!
//! While an operator waits to be redeployed, a red panel with a ring and a
//! countdown lies over its card. The avatar still shows through faintly,
//! which is enough to recognise it the same way.
//!
//! An operator can have half a dozen avatars, each tried at nine positions,
//! so a card is compared with hundreds of templates. Everything that doesn't
//! depend on the card is worked out once, when the operator is added.

use crate::cards::{Card, CARD_WIDTH, CELL, GRID_COLUMNS, GRID_LEFT, GRID_ROWS, GRID_TOP};
use crate::frame::Frame;

/// Where an avatar's top-left corner sits on a card, in reference pixels
/// from the card's top-left corner (measured on recordings).
const AVATAR_OFFSET: (f64, f64) = (-2.0, -1.0);

/// Small shifts tried when laying an avatar over a card, in reference
/// pixels, for cards read a pixel or two off.
const SHIFTS: [f64; 3] = [-3.0, 0.0, 3.0];

/// What an avatar must score unshifted for its shifts to be tried: first
/// only the likely ones, then, if no one matches clearly, any that could
/// still turn out to. With all of the wiki's avatars laid over each other,
/// none that reached 0.72 at some shift scored under 0.54 unshifted, and a
/// card read 3 pixels off both ways still scored 0.15 against its own.
const LIKELY: f64 = 0.5;
const POSSIBLE: f64 = 0.1;

/// Lowest correlation that counts as a match. On recordings a card mostly
/// scores 0.86-0.97 against its own avatar and at most about 0.75 against
/// any of the 1,300 others, skins included. A cooldown card does as well
/// through its red panel: 0.91-0.96 against its own, and at most 0.77
/// against another operator's.
pub const MATCH: f64 = 0.8;

/// How far the best squad member must be ahead of the next best.
pub const MARGIN: f64 = 0.08;

/// Cells on a card.
const CELLS: usize = GRID_COLUMNS * GRID_ROWS;

/// Fewest cells two pictures may be compared by.
const ENOUGH: usize = 100;

/// An avatar laid over a card's cells at one position.
#[derive(Clone)]
struct Template {
    /// The colours, less their mean: every cell's red, then green, then
    /// blue. Zero in cells the avatar doesn't cover.
    colours: Vec<f32>,
    /// 1 for cells the avatar covers fully; its transparent background is
    /// left out as 0.
    covered: Vec<f32>,
    /// How many values are covered: three to a cell.
    count: f64,
    /// Sum of the squares of `colours`.
    squares: f64,
}

/// A card's colours, set out for comparing with templates.
struct Colours {
    /// Less their mean, in the order of [`Template::colours`].
    values: Vec<f32>,
    /// Each cell's three values added up, and their squares.
    sums: Vec<f32>,
    squares: Vec<f32>,
}

/// One colour channel of a cooldown card, without the ring and countdown.
struct Tinted {
    /// Less their mean; zero in cells left out.
    values: Vec<f32>,
    squares: Vec<f32>,
}

#[derive(Clone)]
struct Member {
    id: String,
    avatars: Vec<Avatar>,
}

#[derive(Clone)]
struct Avatar {
    /// Laid over the card where it should be.
    centre: Template,
    /// And shifted a little.
    shifted: Vec<Template>,
}

/// The squad's operators with their avatars, ready to compare with cards.
#[derive(Clone, Default)]
pub struct Squad {
    members: Vec<Member>,
}

impl Squad {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an operator (by the id the battle tracker knows it by) with its
    /// avatars: base art, Elite 2 art, skins. Any square size works; the
    /// wiki's are 180x180 with a transparent background.
    pub fn add(&mut self, id: impl Into<String>, avatars: &[Frame]) {
        // One that covers too little of a card can't match anything.
        let avatars = avatars.iter().filter_map(Avatar::of).collect();
        self.members.push(Member { id: id.into(), avatars });
    }

    pub fn len(&self) -> usize {
        self.members.len()
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// The id of the member at `index`.
    pub fn id(&self, index: usize) -> &str {
        &self.members[index].id
    }

    /// How well a card matches each member's best avatar, in member order.
    pub fn scores(&self, card: &Card) -> Vec<f64> {
        self.best_of_each(-1.0, likeness_to(card))
    }

    /// Each member's best score. Shifts are only tried for avatars that
    /// score `least` without.
    fn best_of_each(&self, least: f64, score: impl Fn(&Template) -> f64) -> Vec<f64> {
        let best_of = |avatar: &Avatar| {
            let centre = score(&avatar.centre);
            let shifted = if centre >= least { avatar.shifted.as_slice() } else { &[] };
            shifted.iter().map(&score).fold(centre, f64::max)
        };
        self.members.iter().map(|m| m.avatars.iter().map(best_of).fold(-1.0, f64::max)).collect()
    }

    /// Who matches clearly, trying no more shifts than it takes.
    fn clear_match(&self, score: impl Fn(&Template) -> f64) -> Option<(usize, f64)> {
        [LIKELY, POSSIBLE].iter().find_map(|&least| clear_best(&self.best_of_each(least, &score)))
    }

    /// How well a cooldown card matches each member's best avatar, in
    /// member order. The red panel lets the avatar show through faintly;
    /// the ring and the countdown over it are left out.
    pub fn cooldown_scores(&self, card: &Card) -> Vec<f64> {
        self.best_of_each(-1.0, tinted_likeness_to(card))
    }

    /// The member a card shows and how well it matched. `None` for cooldown
    /// cards (see [`Squad::identify_cooldown`]) and for cards that match no
    /// one clearly: summons, stage devices, and skins whose avatar wasn't
    /// added.
    pub fn identify(&self, card: &Card) -> Option<(usize, f64)> {
        if card.cooldown {
            return None;
        }
        self.clear_match(likeness_to(card))
    }

    /// The member a cooldown card shows, by the avatar that shows through
    /// its red panel, and how well it matched. `None` for other cards and
    /// when no member matches clearly.
    pub fn identify_cooldown(&self, card: &Card) -> Option<(usize, f64)> {
        if !card.cooldown {
            return None;
        }
        self.clear_match(tinted_likeness_to(card))
    }
}

/// How well a template matches this card.
fn likeness_to(card: &Card) -> impl Fn(&Template) -> f64 {
    let colours = Colours::of(&card.cells);
    move |t| t.likeness(&colours)
}

/// How well a template matches this cooldown card.
fn tinted_likeness_to(card: &Card) -> impl Fn(&Template) -> f64 {
    // The ring and the digits are whitish; the panel, even where the
    // avatar under it is light, is not. Their soft edges go too.
    let white: Vec<bool> = card.cells.iter().map(|&[_, g, b]| g >= 100.0 || b >= 100.0).collect();
    let clear: Vec<f32> = (0..white.len())
        .map(|i| {
            let (c, r) = ((i % GRID_COLUMNS) as i64, (i / GRID_COLUMNS) as i64);
            let clear = (-1..=1).all(|dr| {
                (-1..=1).all(|dc| {
                    let (cc, rr) = (c + dc, r + dr);
                    cc < 0
                        || rr < 0
                        || cc >= GRID_COLUMNS as i64
                        || rr >= GRID_ROWS as i64
                        || !white[rr as usize * GRID_COLUMNS + cc as usize]
                })
            });
            f32::from(u8::from(clear))
        })
        .collect();
    let channels = [0, 1, 2].map(|c| Tinted::of(&card.cells, c, &clear));
    move |t| t.tinted_likeness(&channels, &clear)
}

/// The best score and whose it is, if it's high enough and clearly ahead of
/// the next best.
fn clear_best(scores: &[f64]) -> Option<(usize, f64)> {
    let (best, &score) = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    let second = scores.iter().enumerate().filter(|&(i, _)| i != best).map(|(_, &s)| s).fold(-1.0, f64::max);
    (score >= MATCH && score - second >= MARGIN).then_some((best, score))
}

impl Avatar {
    fn of(picture: &Frame) -> Option<Self> {
        let sums = Sums::of(picture);
        let shifts = SHIFTS.iter().flat_map(|&dy| SHIFTS.map(|dx| (dx, dy))).filter(|&shift| shift != (0.0, 0.0));
        Some(Self {
            centre: sums.template(0.0, 0.0)?,
            shifted: shifts.filter_map(|(dx, dy)| sums.template(dx, dy)).collect(),
        })
    }
}

impl Colours {
    fn of(cells: &[[f32; 3]]) -> Self {
        let mean = cells.iter().flatten().sum::<f32>() / (3 * cells.len().max(1)) as f32;
        let values = (0..3).flat_map(|c| cells.iter().map(move |cell| cell[c] - mean)).collect();
        let sums = cells.iter().map(|cell| cell.iter().map(|v| v - mean).sum()).collect();
        let squares = cells.iter().map(|cell| cell.iter().map(|v| (v - mean) * (v - mean)).sum()).collect();
        Self { values, sums, squares }
    }
}

impl Tinted {
    /// Channel `c`, in the cells where `clear` is 1.
    fn of(cells: &[[f32; 3]], c: usize, clear: &[f32]) -> Self {
        let seen: f32 = clear.iter().sum();
        let mean = cells.iter().zip(clear).map(|(cell, k)| cell[c] * k).sum::<f32>() / seen.max(1.0);
        let values: Vec<f32> = cells.iter().zip(clear).map(|(cell, k)| (cell[c] - mean) * k).collect();
        let squares = values.iter().map(|v| v * v).collect();
        Self { values, squares }
    }
}

impl Template {
    /// How alike the card and the avatar are, from -1 to 1:
    /// [`crate::cards::correlation`] over the covered cells. -1 when there's
    /// nothing to compare.
    fn likeness(&self, card: &Colours) -> f64 {
        let sum = dot(&card.sums, &self.covered);
        let spread = dot(&card.squares, &self.covered) - sum * sum / self.count;
        // The template's own mean is zero, so the card's needn't be taken off.
        let norm = (spread.max(0.0) * self.squares).sqrt();
        if norm > 1e-6 {
            dot(&card.values, &self.colours) / norm
        } else {
            -1.0
        }
    }

    /// The same through the tint of a cooldown card, by the cells where
    /// `clear` is 1: [`crate::cards::tinted_correlation`].
    fn tinted_likeness(&self, card: &[Tinted; 3], clear: &[f32]) -> f64 {
        let n = dot(&self.covered, clear);
        if n < ENOUGH as f64 {
            return -1.0;
        }
        let mut total = 0.0;
        for (channel, avatar) in card.iter().zip(self.colours.chunks_exact(CELLS)) {
            let (a, aa) = (dot(&channel.values, &self.covered), dot(&channel.squares, &self.covered));
            let (b, bb) = (dot(avatar, clear), weighted_squares(avatar, clear));
            let ab = dot(&channel.values, avatar);
            let (spread_a, spread_b) = (aa - a * a / n, bb - b * b / n);
            // A channel without any detail tells nothing.
            if spread_a > 1e-3 && spread_b > 1e-3 {
                total += (ab - a * b / n) / (spread_a * spread_b).sqrt();
            }
        }
        total / 3.0
    }
}

/// The sum of the products, added up in lanes so the compiler can do several
/// at a time.
fn dot(a: &[f32], b: &[f32]) -> f64 {
    let mut lanes = [0f32; 8];
    let (whole_a, whole_b) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = whole_a.remainder().iter().zip(whole_b.remainder()).map(|(x, y)| x * y).sum();
    for (x, y) in whole_a.zip(whole_b) {
        for i in 0..8 {
            lanes[i] += x[i] * y[i];
        }
    }
    lanes.iter().map(|&v| v as f64).sum::<f64>() + rest as f64
}

/// The sum of the squares of `a`, each times its weight.
fn weighted_squares(a: &[f32], weights: &[f32]) -> f64 {
    let mut lanes = [0f32; 8];
    let (whole_a, whole_w) = (a.chunks_exact(8), weights.chunks_exact(8));
    let rest: f32 = whole_a.remainder().iter().zip(whole_w.remainder()).map(|(x, w)| x * x * w).sum();
    for (x, w) in whole_a.zip(whole_w) {
        for i in 0..8 {
            lanes[i] += x[i] * x[i] * w[i];
        }
    }
    lanes.iter().map(|&v| v as f64).sum::<f64>() + rest as f64
}

/// An avatar's colours added up from its top-left corner to every pixel, so
/// the mean of any box takes four look-ups, however big the box is.
struct Sums {
    width: usize,
    height: usize,
    /// Red, green and blue times alpha, and alpha itself; a row and a column
    /// of zeros come first.
    sums: Vec<[u64; 4]>,
}

impl Sums {
    fn of(avatar: &Frame) -> Self {
        let (width, height) = (avatar.width(), avatar.height());
        let mut sums = vec![[0u64; 4]; (width + 1) * (height + 1)];
        for y in 0..height {
            let mut row = [0u64; 4];
            for x in 0..width {
                // Premultiplied, so see-through pixels count for less.
                let a = avatar.alpha(x, y) as u64;
                let [r, g, b] = avatar.rgb(x, y).map(|v| v as u64 * a);
                for (sum, v) in row.iter_mut().zip([r, g, b, a]) {
                    *sum += v;
                }
                let above = sums[y * (width + 1) + x + 1];
                sums[(y + 1) * (width + 1) + x + 1] = [0, 1, 2, 3].map(|i| above[i] + row[i]);
            }
        }
        Self { width, height, sums }
    }

    /// The mean colour of a box of pixels, if it's inside the avatar and
    /// (nearly) covered.
    fn mean(&self, (u0, u1): (i64, i64), (v0, v1): (i64, i64)) -> Option<[f32; 3]> {
        if u0 < 0 || v0 < 0 || u1 > self.width as i64 || v1 > self.height as i64 || u1 <= u0 || v1 <= v0 {
            return None;
        }
        let at = |u: i64, v: i64| self.sums[v as usize * (self.width + 1) + u as usize];
        let (all, left, above, both) = (at(u1, v1), at(u0, v1), at(u1, v0), at(u0, v0));
        let [r, g, b, alpha] = [0, 1, 2, 3].map(|i| (all[i] + both[i] - left[i] - above[i]) as f64);
        let pixels = ((u1 - u0) * (v1 - v0)) as f64;
        (alpha / 255.0 / pixels >= 0.9).then(|| [r, g, b].map(|v| (v / alpha) as f32))
    }

    /// The avatar laid over a card's cells, shifted by (`dx`, `dy`)
    /// reference pixels. `None` if it covers too few of them.
    fn template(&self, dx: f64, dy: f64) -> Option<Template> {
        // Avatar pixels per reference pixel of the card.
        let zoom = self.width as f64 / CARD_WIDTH;
        let half = CELL / 2.0 * zoom;
        let cells: Vec<Option<[f32; 3]>> = (0..CELLS)
            .map(|i| {
                let x = GRID_LEFT + ((i % GRID_COLUMNS) as f64 + 0.5) * CELL;
                let y = GRID_TOP + ((i / GRID_COLUMNS) as f64 + 0.5) * CELL;
                let u = (x - AVATAR_OFFSET.0 - dx) * zoom;
                let v = (y - AVATAR_OFFSET.1 - dy) * zoom;
                let side = |middle: f64| ((middle - half).round() as i64, (middle + half).round() as i64);
                self.mean(side(u), side(v))
            })
            .collect();
        let covered = cells.iter().flatten().count();
        if covered < ENOUGH {
            return None;
        }
        let count = (3 * covered) as f64;
        let mean = (cells.iter().flatten().flatten().map(|&v| v as f64).sum::<f64>() / count) as f32;
        let colours: Vec<f32> =
            (0..3).flat_map(|c| cells.iter().map(move |cell| cell.map_or(0.0, |rgb| rgb[c] - mean))).collect();
        Some(Template {
            squares: dot(&colours, &colours),
            colours,
            covered: cells.iter().map(|cell| f32::from(u8::from(cell.is_some()))).collect(),
            count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Colours, Sums, Tinted, CELLS, SHIFTS};
    use crate::cards::{correlation, read_bar, tinted_correlation};
    use crate::frame::Frame;
    use crate::squad::Squad;
    use crate::testing::{avatar, layout, screen, squad, Spec, HEIGHT, WIDTH};

    #[test]
    fn recognises_members_on_their_cards() {
        let (a, b, stranger) = (avatar(1), avatar(2), avatar(3));
        let squad = squad(&[("a", &a), ("b", &b)]);
        let px = screen(&[
            Spec::Card(&stranger, 3),
            Spec::Card(&b, 2),
            Spec::Card(&a, 1),
            Spec::Covered(&a, 1),
            Spec::Cooldown(&b, 2),
        ]);
        let bar = read_bar(&Frame::packed(WIDTH, HEIGHT, &px).unwrap(), &layout());
        let who: Vec<Option<usize>> = bar.cards.iter().map(|c| squad.identify(c).map(|(m, _)| m)).collect();
        // Right to left: cooldown, covered a, a, b, stranger.
        assert_eq!(who, vec![None, None, Some(0), Some(1), None]);
        let (_, score) = squad.identify(&bar.cards[2]).unwrap();
        assert!(score > 0.95, "score {score}");
    }

    #[test]
    fn recognises_members_on_cooldown_cards() {
        let (a, b, stranger) = (avatar(1), avatar(2), avatar(3));
        let squad = squad(&[("a", &a), ("b", &b)]);
        let px =
            screen(&[Spec::Cooldown(&stranger, 3), Spec::Cooldown(&b, 2), Spec::Cooldown(&a, 1), Spec::Card(&a, 1)]);
        let bar = read_bar(&Frame::packed(WIDTH, HEIGHT, &px).unwrap(), &layout());
        let who: Vec<Option<usize>> = bar.cards.iter().map(|c| squad.identify_cooldown(c).map(|(m, _)| m)).collect();
        // Right to left: a ready (not a cooldown card), a, b, stranger.
        assert_eq!(who, vec![None, Some(0), Some(1), None]);
        let (_, score) = squad.identify_cooldown(&bar.cards[1]).unwrap();
        assert!(score > 0.9, "score {score}");
    }

    /// A player can set any skin on any day, so all the avatars are tried.
    #[test]
    fn recognises_a_member_in_any_of_its_skins() {
        let (base, skin, other_skin, b) = (avatar(1), avatar(4), avatar(5), avatar(2));
        let picture = |pixels| Frame::packed(180, 180, pixels).unwrap();
        let mut squad = Squad::new();
        squad.add("a", &[picture(&base), picture(&skin), picture(&other_skin)]);
        squad.add("b", &[picture(&b)]);
        let px = screen(&[Spec::Cooldown(&skin, 1), Spec::Card(&b, 2), Spec::Card(&other_skin, 1), Spec::Card(&skin, 1)]);
        let bar = read_bar(&Frame::packed(WIDTH, HEIGHT, &px).unwrap(), &layout());
        let who: Vec<Option<usize>> = bar.cards.iter().map(|c| squad.identify(c).map(|(m, _)| m)).collect();
        assert_eq!(who, vec![Some(0), Some(0), Some(1), None]);
        assert_eq!(squad.identify_cooldown(&bar.cards[3]).map(|(m, _)| m), Some(0));
    }

    /// The worked-out-beforehand scores are the plain correlations.
    #[test]
    fn scores_are_the_plain_correlations() {
        let pictures: Vec<Vec<u8>> = (1..4).map(avatar).collect();
        let px = screen(&[Spec::Cooldown(&pictures[0], 1), Spec::Card(&pictures[1], 2), Spec::Card(&pictures[0], 1)]);
        let bar = read_bar(&Frame::packed(WIDTH, HEIGHT, &px).unwrap(), &layout());
        for picture in &pictures {
            let sums = Sums::of(&Frame::packed(180, 180, picture).unwrap());
            for (dx, dy) in SHIFTS.iter().flat_map(|&dx| SHIFTS.map(|dy| (dx, dy))) {
                let t = sums.template(dx, dy).unwrap();
                let cells: Vec<[f32; 3]> = (0..CELLS).map(|i| [0, 1, 2].map(|c| t.colours[c * CELLS + i])).collect();
                let valid: Vec<bool> = t.covered.iter().map(|&c| c == 1.0).collect();
                for card in &bar.cards {
                    let plain = correlation(&card.cells, &cells, Some(&valid)).unwrap();
                    let fast = t.likeness(&Colours::of(&card.cells));
                    assert!((plain - fast).abs() < 1e-4, "{plain} {fast}");

                    // Every seventh cell left out, as if a countdown covered it.
                    let clear: Vec<f32> = (0..CELLS).map(|i| if i % 7 == 0 { 0.0 } else { 1.0 }).collect();
                    let both: Vec<bool> = valid.iter().zip(&clear).map(|(&v, &c)| v && c == 1.0).collect();
                    let plain = tinted_correlation(&card.cells, &cells, &both).unwrap();
                    let channels = [0, 1, 2].map(|c| Tinted::of(&card.cells, c, &clear));
                    let fast = t.tinted_likeness(&channels, &clear);
                    assert!((plain - fast).abs() < 1e-4, "{plain} {fast}");
                }
            }
        }
    }

    /// A card read a few pixels off scores badly unshifted, and must still
    /// be recognised.
    #[test]
    fn recognises_a_card_read_a_little_off() {
        let (a, b) = (avatar(1), avatar(2));
        let squad = squad(&[("a", &a), ("b", &b)]);
        let px = screen(&[Spec::Cooldown(&b, 2), Spec::Card(&a, 1)]);
        for (dx, dy) in SHIFTS.iter().flat_map(|&dx| SHIFTS.map(|dy| (dx, dy))) {
            // The picture moves under the grid the cards are read with.
            let mut bar = read_bar(&Frame::packed(WIDTH, HEIGHT, &px).unwrap(), &layout());
            for (card, picture) in bar.cards.iter_mut().zip([&a, &b]) {
                let t = Sums::of(&Frame::packed(180, 180, picture).unwrap()).template(dx, dy).unwrap();
                let tint = if card.cooldown { 0.2 } else { 1.0 };
                card.cells = (0..CELLS).map(|i| [0, 1, 2].map(|c| t.colours[c * CELLS + i] * tint + 40.0)).collect();
            }
            assert_eq!(squad.identify(&bar.cards[0]).map(|(m, _)| m), Some(0), "off by {dx}, {dy}");
            assert_eq!(squad.identify_cooldown(&bar.cards[1]).map(|(m, _)| m), Some(1), "off by {dx}, {dy}");
        }
    }
}
