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

use crate::cards::{correlation, tinted_correlation, Card, CARD_WIDTH, CELL, GRID_COLUMNS, GRID_LEFT, GRID_ROWS, GRID_TOP};
use crate::frame::Frame;

/// Where an avatar's top-left corner sits on a card, in reference pixels
/// from the card's top-left corner (measured on recordings).
const AVATAR_OFFSET: (f64, f64) = (-2.0, -1.0);

/// Small shifts tried when laying an avatar over a card, in reference
/// pixels, for cards read a pixel or two off.
const SHIFTS: [f64; 3] = [-3.0, 0.0, 3.0];

/// Lowest correlation that counts as a match. On recordings a card scores
/// 0.93-0.97 against its own avatar and at most about 0.72 against any of
/// the 800 others. A cooldown card does as well through its red panel:
/// 0.94-0.96 against its own, and at most 0.74 for a card whose avatar isn't
/// among them.
pub const MATCH: f64 = 0.8;

/// How far the best squad member must be ahead of the next best.
pub const MARGIN: f64 = 0.08;

#[derive(Clone)]
struct Template {
    cells: Vec<[f32; 3]>,
    /// Cells the avatar covers fully; its transparent background is left out.
    valid: Vec<bool>,
}

#[derive(Clone)]
struct Member {
    id: String,
    templates: Vec<Template>,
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
        let mut templates = Vec::new();
        for avatar in avatars {
            for &dy in &SHIFTS {
                for &dx in &SHIFTS {
                    templates.push(template(avatar, dx, dy));
                }
            }
        }
        self.members.push(Member { id: id.into(), templates });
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
        self.members
            .iter()
            .map(|m| {
                m.templates
                    .iter()
                    .filter_map(|t| correlation(&card.cells, &t.cells, Some(&t.valid)))
                    .fold(-1.0, f64::max)
            })
            .collect()
    }

    /// How well a cooldown card matches each member's best avatar, in
    /// member order. The red panel lets the avatar show through faintly;
    /// the ring and the countdown over it are left out.
    pub fn cooldown_scores(&self, card: &Card) -> Vec<f64> {
        // The ring and the digits are whitish; the panel, even where the
        // avatar under it is light, is not. Their soft edges go too.
        let white: Vec<bool> = card.cells.iter().map(|&[_, g, b]| g >= 100.0 || b >= 100.0).collect();
        let clear: Vec<bool> = (0..white.len())
            .map(|i| {
                let (c, r) = ((i % GRID_COLUMNS) as i64, (i / GRID_COLUMNS) as i64);
                (-1..=1).all(|dr| {
                    (-1..=1).all(|dc| {
                        let (cc, rr) = (c + dc, r + dr);
                        cc < 0
                            || rr < 0
                            || cc >= GRID_COLUMNS as i64
                            || rr >= GRID_ROWS as i64
                            || !white[rr as usize * GRID_COLUMNS + cc as usize]
                    })
                })
            })
            .collect();
        self.members
            .iter()
            .map(|m| {
                m.templates
                    .iter()
                    .filter_map(|t| {
                        let valid: Vec<bool> = t.valid.iter().zip(&clear).map(|(&v, &c)| v && c).collect();
                        tinted_correlation(&card.cells, &t.cells, &valid)
                    })
                    .fold(-1.0, f64::max)
            })
            .collect()
    }

    /// The member a card shows and how well it matched. `None` for cooldown
    /// cards (see [`Squad::identify_cooldown`]) and for cards that match no
    /// one clearly: summons, stage devices, and skins whose avatar wasn't
    /// added.
    pub fn identify(&self, card: &Card) -> Option<(usize, f64)> {
        if card.cooldown {
            return None;
        }
        clear_best(&self.scores(card))
    }

    /// The member a cooldown card shows, by the avatar that shows through
    /// its red panel, and how well it matched. `None` for other cards and
    /// when no member matches clearly.
    pub fn identify_cooldown(&self, card: &Card) -> Option<(usize, f64)> {
        if !card.cooldown {
            return None;
        }
        clear_best(&self.cooldown_scores(card))
    }
}

/// The best score and whose it is, if it's high enough and clearly ahead of
/// the next best.
fn clear_best(scores: &[f64]) -> Option<(usize, f64)> {
    let (best, &score) = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    let second = scores.iter().enumerate().filter(|&(i, _)| i != best).map(|(_, &s)| s).fold(-1.0, f64::max);
    (score >= MATCH && score - second >= MARGIN).then_some((best, score))
}

/// An avatar laid over a card's cells, shifted by (`dx`, `dy`) reference
/// pixels.
fn template(avatar: &Frame, dx: f64, dy: f64) -> Template {
    // Avatar pixels per reference pixel of the card.
    let zoom = avatar.width() as f64 / CARD_WIDTH;
    let half = CELL / 2.0 * zoom;
    let (w, h) = (avatar.width() as i64, avatar.height() as i64);
    let mut cells = Vec::with_capacity(GRID_COLUMNS * GRID_ROWS);
    let mut valid = Vec::with_capacity(GRID_COLUMNS * GRID_ROWS);
    for r in 0..GRID_ROWS {
        for c in 0..GRID_COLUMNS {
            let x = GRID_LEFT + (c as f64 + 0.5) * CELL;
            let y = GRID_TOP + (r as f64 + 0.5) * CELL;
            let u = (x - AVATAR_OFFSET.0 - dx) * zoom;
            let v = (y - AVATAR_OFFSET.1 - dy) * zoom;
            let (u0, u1) = ((u - half).round() as i64, (u + half).round() as i64);
            let (v0, v1) = ((v - half).round() as i64, (v + half).round() as i64);
            if u0 < 0 || v0 < 0 || u1 > w || v1 > h || u1 <= u0 || v1 <= v0 {
                cells.push([0.0; 3]);
                valid.push(false);
                continue;
            }
            // Premultiplied, so see-through pixels count for less.
            let (mut acc, mut alpha, mut n) = ([0f64; 3], 0f64, 0f64);
            for py in v0..v1 {
                for px in u0..u1 {
                    let (px, py) = (px as usize, py as usize);
                    let a = avatar.alpha(px, py) as f64 / 255.0;
                    let rgb = avatar.rgb(px, py);
                    for i in 0..3 {
                        acc[i] += rgb[i] as f64 * a;
                    }
                    alpha += a;
                    n += 1.0;
                }
            }
            if alpha / n < 0.9 {
                cells.push([0.0; 3]);
                valid.push(false);
            } else {
                cells.push(acc.map(|v| (v / alpha) as f32));
                valid.push(true);
            }
        }
    }
    Template { cells, valid }
}

#[cfg(test)]
mod tests {
    use crate::cards::read_bar;
    use crate::frame::Frame;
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
}
