//! Turns changes in the deploy bar into deploy and retreat events.
//!
//! An operator's card leaves the bar when it's placed and comes back when
//! the operator leaves the field (retreated or knocked out), first as a red
//! cooldown card, then as a normal card once it can be placed again. The
//! red panel lets the avatar show through, so a cooldown card is recognised
//! like any other. Summons and stage devices cool down too, and match no
//! one.
//!
//! So on every reading each squad member's card is ready, cooling down, or
//! not in the bar. The events follow from how that changes from one settled
//! reading to the next, whatever went unseen in between:
//!
//! | Before | Now | What happened |
//! |---|---|---|
//! | ready | gone | placed |
//! | ready | cooling down | placed, and already off the field again |
//! | gone | cooling down or ready | left the field |
//! | cooling down | gone | placed again as soon as it could be |
//! | cooling down | ready | nothing: it can be placed again |

use std::collections::BTreeSet;

use dps_core::BattleEvent;

use crate::cards::{correlation, icon_correlation, Bar, Card};
use crate::squad::Squad;

/// Readings a change in the bar must hold before it counts: cards slide for
/// a few frames after one is placed.
pub const CONFIRM_FRAMES: u32 = 3;

/// Readings needed when several cards leave at once. Placing operators one
/// after another takes longer than [`CONFIRM_FRAMES`]; several cards going
/// at once is more often something passing over the bar.
pub const CONFIRM_MANY_FRAMES: u32 = 15;

/// How alike a card must be to a member's card as last seen to count as it
/// when the avatar match alone isn't sure (part of it hidden, or dimmed).
const SAME_CARD: f64 = 0.85;

/// How alike two class icons must be to count as the same class.
const SAME_ICON: f64 = 0.6;

/// How alike a card must be to the card in the same place on the previous
/// frame to count as still. Anything less means it's moving, or an effect is
/// playing over it.
const STEADY: f64 = 0.97;

/// A squad member placed on the field or leaving it, by index into the
/// squad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Placed on the field. Its card was last seen in the bar `unseen`
    /// readings ago: it was placed some time since then.
    Deployed { member: usize, unseen: u64 },
    /// Retreated by the player or knocked out.
    Retreated(usize),
}

impl Change {
    /// The event for the battle tracker.
    pub fn event(self, squad: &Squad) -> BattleEvent {
        match self {
            Self::Deployed { member, .. } => BattleEvent::Deployed { op: squad.id(member).to_string() },
            Self::Retreated(m) => BattleEvent::Retreated { op: squad.id(m).to_string() },
        }
    }
}

/// Which squad members' cards are in the bar: ready to be placed, or
/// cooling down.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Reading {
    ready: BTreeSet<usize>,
    cooling: BTreeSet<usize>,
}

impl Reading {
    fn has(&self, member: usize) -> bool {
        self.ready.contains(&member) || self.cooling.contains(&member)
    }
}

#[derive(Default)]
pub struct Deploys {
    confirmed: Option<Reading>,
    /// Who each packed card showed in the confirmed reading, right to left,
    /// and the cards themselves.
    confirmed_slots: Vec<Option<usize>>,
    confirmed_cards: Vec<Card>,
    pending: Option<(Reading, Vec<Option<usize>>, u32)>,
    deployed: BTreeSet<usize>,
    /// Each member's card as last seen ready.
    last_seen: Vec<Option<Card>>,
    /// The reading each member's card was last recognised in the bar on,
    /// ready or cooling down.
    last_in_bar: Vec<u64>,
    /// Members whose card is in the bar on the latest reading.
    in_bar: Vec<usize>,
    /// How many times the bar has been read.
    reading: u64,
    /// The cards read last time with who they showed, to skip matching
    /// avatars again for cards that haven't changed.
    previous: Vec<(Card, Option<usize>)>,
}

impl Deploys {
    pub fn new() -> Self {
        Self::default()
    }

    /// Squad members currently on the field, as far as the bar tells.
    pub fn deployed(&self) -> impl Iterator<Item = usize> + '_ {
        self.deployed.iter().copied()
    }

    /// Squad members whose card was in the bar on the latest reading, ready
    /// or cooling down: they can't be on the field, whatever else looks
    /// like it.
    pub fn in_bar(&self) -> &[usize] {
        &self.in_bar
    }

    /// Reads one frame's bar and returns the changes it confirms. Readings
    /// are skipped while part of the bar seems hidden, or while a card no one
    /// is recognised on is still changing.
    pub fn update(&mut self, bar: &Bar, squad: &Squad) -> Vec<Change> {
        if squad.is_empty() {
            return Vec::new();
        }
        if self.last_seen.len() < squad.len() {
            self.last_seen.resize(squad.len(), None);
            self.last_in_bar.resize(squad.len(), 0);
        }
        self.reading += 1;
        let steady: Vec<bool> = bar
            .cards
            .iter()
            .map(|card| {
                self.previous.iter().any(|(c, _)| {
                    c.slot == card.slot && correlation(&c.cells, &card.cells, None).is_some_and(|r| r >= STEADY)
                })
            })
            .collect();
        let mut who = self.identify(bar, squad);
        self.in_bar = who.iter().flatten().copied().collect();
        // A gap between cards means one in between is hidden.
        let packed = bar.packed();
        if packed < bar.cards.len() {
            return Vec::new();
        }
        let cards = &bar.cards[..];
        // A card no one is recognised on that changed since the last frame
        // may be a member's card with something moving over it (cards
        // swapping places, a highlight): wait for it to settle. Cooldown
        // cards always change: their countdown runs.
        if cards.iter().zip(&who).zip(&steady).any(|((c, w), &s)| !c.cooldown && w.is_none() && !s) {
            return Vec::new();
        }

        // A member's card that can't be recognised right now (something
        // over its avatar) but still shows the member's class, where the
        // member's card was and in the same state, in a bar that hasn't
        // moved, is still that member's. Not a card that was somewhere else
        // in the bar before: that one slid in. The card keeps the member
        // from here on for as long as it looks the same, whatever the rest
        // of the bar does.
        if let (Some(confirmed), true) = (&self.confirmed, self.confirmed_slots.len() == packed) {
            for slot in 0..packed {
                if let (None, Some(m)) = (who[slot], self.confirmed_slots[slot]) {
                    let card = &cards[slot];
                    let same_state = card.cooldown == confirmed.cooling.contains(&m);
                    let slid_in = self.confirmed_cards.iter().any(|c| {
                        c.slot != slot && correlation(&c.cells, &card.cells, None).is_some_and(|r| r >= STEADY)
                    });
                    if same_state && !slid_in && self.class_fits(m, card) && !who.contains(&Some(m)) {
                        who[slot] = Some(m);
                        self.in_bar.push(m);
                        self.last_in_bar[m] = self.reading;
                        self.previous[slot].1 = Some(m);
                    }
                }
            }
        }

        let mut reading = Reading::default();
        for (card, member) in cards.iter().zip(&who) {
            if let Some(m) = *member {
                if card.cooldown {
                    reading.cooling.insert(m);
                } else {
                    reading.ready.insert(m);
                }
            }
        }

        if self.confirmed.as_ref() == Some(&reading) {
            self.pending = None;
            self.confirmed_slots = who;
            self.confirmed_cards = cards.to_vec();
            return Vec::new();
        }
        let count = match &self.pending {
            Some((r, _, n)) if *r == reading => n + 1,
            _ => 1,
        };
        let leaving = self.confirmed.as_ref().map_or(0, |c| c.ready.iter().filter(|&&m| !reading.has(m)).count());
        if count < if leaving > 1 { CONFIRM_MANY_FRAMES } else { CONFIRM_FRAMES } {
            self.pending = Some((reading, who, count));
            return Vec::new();
        }
        self.pending = None;
        self.confirmed_slots = who;
        self.confirmed_cards = cards.to_vec();
        let Some(before) = self.confirmed.replace(reading.clone()) else {
            // The first reading: whoever is on the field already is unknown.
            return Vec::new();
        };
        self.change(&before, &reading)
    }

    /// Whether a card's class icon is the member's, as far as is known.
    fn class_fits(&self, member: usize, card: &Card) -> bool {
        self.last_seen[member].as_ref().is_none_or(|seen| icon_correlation(&seen.icon, &card.icon) >= SAME_ICON)
    }

    /// Who each card shows. A ready card: the same as last frame if it
    /// hasn't changed, otherwise by avatar, otherwise by likeness to a
    /// member's card as last seen. A cooldown card: by the avatar under its
    /// red panel, if the class icon is that member's too.
    fn identify(&mut self, bar: &Bar, squad: &Squad) -> Vec<Option<usize>> {
        let mut who = Vec::with_capacity(bar.cards.len());
        // Cards matched to their avatar on this reading: only those are
        // kept as what the member's card looks like.
        let mut by_avatar = vec![false; bar.cards.len()];
        for (i, card) in bar.cards.iter().enumerate() {
            if card.cooldown {
                who.push(squad.identify_cooldown(card).map(|(m, _)| m).filter(|&m| self.class_fits(m, card)));
                continue;
            }
            let unchanged = self
                .previous
                .iter()
                .find(|(c, _)| !c.cooldown && correlation(&c.cells, &card.cells, None).is_some_and(|r| r >= 0.97))
                .map(|&(_, m)| m);
            let matched = if unchanged.is_none() { squad.identify(card).map(|(m, _)| m) } else { None };
            by_avatar[i] = matched.is_some();
            let member = match unchanged {
                Some(m) => m,
                None => matched.or_else(|| {
                    // Not sure from the avatar: the member whose last seen
                    // card this is most like, if it's close.
                    self.last_seen
                        .iter()
                        .enumerate()
                        .filter_map(|(m, c)| Some((m, correlation(&c.as_ref()?.cells, &card.cells, None)?)))
                        .filter(|&(_, r)| r >= SAME_CARD)
                        .max_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(m, _)| m)
                }),
            };
            who.push(member);
        }
        // One card per member: if two claim the same one, neither is sure.
        for i in 0..who.len() {
            if let Some(m) = who[i] {
                if who.iter().filter(|&&w| w == Some(m)).count() > 1 {
                    for w in who.iter_mut().filter(|w| **w == Some(m)) {
                        *w = None;
                    }
                }
            }
        }
        for (i, (card, member)) in bar.cards.iter().zip(&who).enumerate() {
            if let Some(m) = *member {
                self.last_in_bar[m] = self.reading;
                if by_avatar[i] {
                    self.last_seen[m] = Some(card.clone());
                }
            }
        }
        self.previous = bar.cards.iter().cloned().zip(who.iter().copied()).collect();
        who
    }

    fn change(&mut self, before: &Reading, now: &Reading) -> Vec<Change> {
        let mut events = Vec::new();

        // Back in the bar, cooling down or ready: they left the field.
        // These come first, so that a tile one operator just left is free
        // for the next one's bars.
        for &m in now.cooling.iter().chain(&now.ready) {
            if !before.has(m) && self.deployed.remove(&m) {
                events.push(Change::Retreated(m));
            }
        }

        // Ready before and cooling down now: placed, and off the field
        // again before the bar was seen to settle in between.
        for &m in before.ready.intersection(&now.cooling) {
            events.push(Change::Deployed { member: m, unseen: 0 });
            events.push(Change::Retreated(m));
        }

        // Gone from the bar: placed on the field. For a card that was
        // cooling down, that's the operator placed again before its card
        // was seen ready.
        for &m in before.ready.iter().chain(&before.cooling) {
            if !now.has(m) && self.deployed.insert(m) {
                events.push(Change::Deployed { member: m, unseen: self.reading - self.last_in_bar[m] });
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::read_bar;
    use crate::frame::Frame;
    use crate::testing::{avatar, layout, screen, squad, Spec, HEIGHT, WIDTH};
    use Spec::{Card, Cooldown, Covered, Hidden};

    fn bar_of(cards: &[Spec]) -> Bar {
        let px = screen(cards);
        read_bar(&Frame::packed(WIDTH, HEIGHT, &px).unwrap(), &layout())
    }

    /// Shows the same bar for a number of frames.
    fn show(deploys: &mut Deploys, squad: &Squad, cards: &[Spec], frames: usize) -> Vec<BattleEvent> {
        let bar = bar_of(cards);
        (0..frames).flat_map(|_| deploys.update(&bar, squad)).map(|change| change.event(squad)).collect()
    }

    fn deployed(op: &str) -> BattleEvent {
        BattleEvent::Deployed { op: op.into() }
    }

    fn retreated(op: &str) -> BattleEvent {
        BattleEvent::Retreated { op: op.into() }
    }

    /// Members a (class 1) and b (class 2), and a stage device s (class 3).
    fn setup() -> (Vec<u8>, Vec<u8>, Vec<u8>, Squad) {
        let (a, b, s) = (avatar(1), avatar(2), avatar(3));
        let squad = squad(&[("a", &a), ("b", &b)]);
        (a, b, s, squad)
    }

    #[test]
    fn placing_and_retreating_an_operator() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        // The first reading only sets where things start.
        assert!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5).is_empty());
        // a is placed: its card goes and the cards left of it slide right.
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2)], 5), vec![deployed("a")]);
        assert_eq!(d.deployed().collect::<Vec<_>>(), vec![0]);
        // a leaves the field: its card is back, cooling down.
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Cooldown(&a, 1)], 5), vec![retreated("a")]);
        assert_eq!(d.deployed().count(), 0);
        // And then ready to be placed again.
        assert!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5).is_empty());
    }

    #[test]
    fn a_change_must_last_a_few_frames() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        assert!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2)], 2).is_empty());
        assert!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5).is_empty());
        assert_eq!(d.deployed().count(), 0);
    }

    #[test]
    fn a_covered_card_in_its_place_still_counts() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        assert!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Covered(&a, 1)], 10).is_empty());
        assert!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5).is_empty());
    }

    #[test]
    fn another_card_moving_into_its_place_is_not_the_member() {
        let (a, b, s, squad) = setup();
        let summon = avatar(4);
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&b, 2), Card(&a, 1), Card(&s, 3)], 5);
        // a is placed and brings a summon card: the bar keeps its length and
        // the device slides into a's place.
        assert_eq!(show(&mut d, &squad, &[Card(&b, 2), Card(&s, 3), Card(&summon, 4)], 5), vec![deployed("a")]);
    }

    #[test]
    fn cards_changing_under_an_effect_are_waited_out() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        // a and s swap places under a swirling effect: neither shows its
        // avatar, and their class icons swap first.
        for i in 0..8 {
            let (swirl_left, swirl_right) = (avatar(100 + i), avatar(200 + i));
            let events = show(&mut d, &squad, &[Card(&swirl_left, 1), Card(&b, 2), Card(&swirl_right, 3)], 1);
            assert!(events.is_empty(), "frame {i}: {events:?}");
        }
        assert!(show(&mut d, &squad, &[Card(&a, 1), Card(&b, 2), Card(&s, 3)], 5).is_empty());
        assert_eq!(d.deployed().count(), 0);
    }

    #[test]
    fn a_device_cooling_down_is_not_a_retreat() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&b, 2), Card(&a, 1), Card(&s, 3)], 5);
        assert_eq!(show(&mut d, &squad, &[Card(&b, 2), Card(&s, 3)], 5), vec![deployed("a")]);
        // The device is used and cools down. Its card isn't a's, even drawn
        // with a's class icon.
        assert!(show(&mut d, &squad, &[Card(&b, 2), Cooldown(&s, 1)], 5).is_empty());
        assert_eq!(d.deployed().collect::<Vec<_>>(), vec![0]);
    }

    #[test]
    fn a_bar_with_a_hidden_card_is_skipped() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        assert!(show(&mut d, &squad, &[Card(&s, 3), Hidden, Card(&a, 1)], 10).is_empty());
    }

    #[test]
    fn several_cards_leaving_at_once_take_longer() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        assert!(show(&mut d, &squad, &[Card(&s, 3)], 10).is_empty());
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3)], 10), vec![deployed("a"), deployed("b")]);
    }

    #[test]
    fn of_two_operators_of_one_class_the_one_on_the_cooldown_card_left() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        // Both are of class 1, and both are placed.
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 1), Card(&a, 1)], 5);
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 1)], 5), vec![deployed("a")]);
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3)], 5), vec![deployed("b")]);
        // The cooldown card shows who left, not just a class.
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3), Cooldown(&b, 1)], 5), vec![retreated("b")]);
        assert_eq!(d.deployed().collect::<Vec<_>>(), vec![0]);
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3), Cooldown(&b, 1), Cooldown(&a, 1)], 5), vec![retreated("a")]);
    }

    #[test]
    fn a_cooldown_card_of_a_unit_outside_the_squad_is_nobodys() {
        let (a, b, s, squad) = setup();
        let other = avatar(4);
        let mut d = Deploys::new();
        // A unit of a's class that isn't in the squad is on the field too.
        show(&mut d, &squad, &[Card(&other, 1), Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        assert_eq!(show(&mut d, &squad, &[Card(&other, 1), Card(&s, 3), Card(&b, 2)], 5), vec![deployed("a")]);
        assert!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2)], 5).is_empty());
        // It leaves the field. That's not a, now or at any later change.
        assert!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Cooldown(&other, 1)], 5).is_empty());
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3), Cooldown(&other, 1)], 5), vec![deployed("b")]);
        assert_eq!(d.deployed().collect::<Vec<_>>(), vec![0, 1]);
    }

    #[test]
    fn placed_and_gone_again_before_the_bar_settled() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        // a is dropped and retreated at once: its card is seen gone on too
        // few readings to count, and then it's back, cooling down.
        assert!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2)], 2).is_empty());
        let events = show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Cooldown(&a, 1)], 5);
        assert_eq!(events, vec![deployed("a"), retreated("a")]);
        assert_eq!(d.deployed().count(), 0);
    }

    #[test]
    fn placed_again_before_its_card_was_seen_ready() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2)], 5);
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Cooldown(&a, 1)], 5), vec![retreated("a")]);
        // The moment its cooldown ends it's placed again: the cooldown card
        // is gone and the ready card never shows.
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2)], 5), vec![deployed("a")]);
        assert_eq!(d.deployed().collect::<Vec<_>>(), vec![0]);
    }

    #[test]
    fn one_leaving_as_the_next_is_placed_comes_out_in_that_order() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2)], 5);
        // a is retreated and b dropped in its place before the bar is read
        // again.
        let events = show(&mut d, &squad, &[Card(&s, 3), Cooldown(&a, 1)], 5);
        assert_eq!(events, vec![retreated("a"), deployed("b")]);
    }

    #[test]
    fn a_covered_cooldown_card_in_its_place_still_counts() {
        let (a, b, s, squad) = setup();
        let hidden = avatar(9);
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2)], 5);
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Cooldown(&a, 1)], 5);
        // Something hides the avatar under a's cooldown card: it isn't
        // taken for a being placed again.
        assert!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Cooldown(&hidden, 1)], 10).is_empty());
        assert_eq!(d.deployed().count(), 0);
    }

    #[test]
    fn a_cooldown_card_taking_a_ready_cards_place_is_not_that_member() {
        let (a, b, s, squad) = setup();
        let other = avatar(9);
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        // a is placed, and where its card was there is now the cooldown
        // card of some unit of its class: a didn't come back.
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Cooldown(&other, 1)], 5), vec![deployed("a")]);
        assert_eq!(d.deployed().collect::<Vec<_>>(), vec![0]);
    }

    #[test]
    fn a_cooldown_card_must_show_the_members_class_too() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2)], 5);
        // A cooldown card that looks like a's avatar under another class
        // icon isn't a's.
        assert!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Cooldown(&a, 2)], 5).is_empty());
        assert_eq!(d.deployed().collect::<Vec<_>>(), vec![0]);
    }

    #[test]
    fn a_covered_card_stays_its_members_when_the_bar_grows() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 5);
        assert_eq!(show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2)], 5), vec![deployed("a")]);
        // Something covers b's card, and while it does a's card comes back
        // at the other end of the bar: b's card hasn't gone anywhere.
        assert!(show(&mut d, &squad, &[Card(&s, 3), Covered(&b, 2)], 10).is_empty());
        let events = show(&mut d, &squad, &[Cooldown(&a, 1), Card(&s, 3), Covered(&b, 2)], 5);
        assert_eq!(events, vec![retreated("a")]);
        assert_eq!(d.deployed().count(), 0);
        assert!(show(&mut d, &squad, &[Cooldown(&a, 1), Card(&s, 3), Card(&b, 2)], 5).is_empty());
    }

    #[test]
    fn a_look_alike_card_sliding_into_its_place_is_not_the_member() {
        let (a, b, _, squad) = setup();
        let (other, new) = (avatar(4), avatar(5));
        let mut d = Deploys::new();
        // A card of a's class that isn't in the squad sits next to a's.
        show(&mut d, &squad, &[Card(&b, 2), Card(&a, 1), Card(&other, 1)], 5);
        // a is placed and a new card joins at the far end: the other card
        // slides into a's place, and the bar is as long as before.
        let events = show(&mut d, &squad, &[Card(&b, 2), Card(&other, 1), Card(&new, 4)], 5);
        assert_eq!(events, vec![deployed("a")]);
    }

    #[test]
    fn a_look_alike_card_sliding_into_the_next_ones_place_is_not_it_either() {
        let (a, b, _, squad) = setup();
        let other = avatar(4);
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&other, 2), Card(&b, 2), Card(&a, 1)], 5);
        assert_eq!(show(&mut d, &squad, &[Card(&other, 2), Card(&b, 2)], 5), vec![deployed("a")]);
        // a leaves and b is placed: a's cooldown card joins at the left and
        // the other card of b's class slides into b's place.
        let events = show(&mut d, &squad, &[Cooldown(&a, 1), Card(&other, 2)], 5);
        assert_eq!(events, vec![retreated("a"), deployed("b")]);
    }

    #[test]
    fn a_placed_operator_is_reported_with_when_its_card_was_last_seen() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        let all = bar_of(&[Card(&s, 3), Card(&b, 2), Card(&a, 1)]);
        for _ in 0..5 {
            assert!(d.update(&all, &squad).is_empty());
        }
        // a's card is gone; the bar is read four times before that counts.
        let gone = bar_of(&[Card(&s, 3), Card(&b, 2)]);
        let changes: Vec<Change> = (0..4).flat_map(|_| d.update(&gone, &squad)).collect();
        assert_eq!(changes, vec![Change::Deployed { member: 0, unseen: 4 }]);
    }

    #[test]
    fn tells_whose_cards_are_in_the_bar() {
        let (a, b, s, squad) = setup();
        let mut d = Deploys::new();
        show(&mut d, &squad, &[Card(&s, 3), Card(&b, 2), Card(&a, 1)], 1);
        assert_eq!(d.in_bar(), [0, 1]);
        // A cooldown card counts from the first reading it shows on.
        show(&mut d, &squad, &[Card(&s, 3), Cooldown(&a, 1)], 1);
        assert_eq!(d.in_bar(), [0]);
        show(&mut d, &squad, &[Card(&s, 3)], 1);
        assert!(d.in_bar().is_empty());
    }
}
