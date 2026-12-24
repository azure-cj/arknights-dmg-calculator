//! Follows the skill bar of each operator on the field and reports skills
//! starting and ending.
//!
//! Operators don't move, so a pair of bars that stays in one place is one
//! operator. Whose it is comes from timing: an operator's bars show up when
//! it's placed, which is after its card was last seen in the deploy bar and
//! before the deploy bar reports the card gone. So a squad member just
//! reported gets the first new bars to have appeared since its card was last
//! seen.
//!
//! Placing an operator by hand dims the screen, and its bars show as soon
//! as the screen is back to normal. That narrows it down: the bars must have
//! appeared in a stretch of play that began after the card was last seen,
//! and early in it. With no dimming in between (operators placed by
//! auto-deploy), any new bars since the card was last seen will do.
//!
//! Some scenery looks like a health bar (the edges of the blue box around a
//! tile to defend, for one), and it can light up right after the screen
//! comes back too. So every place a bar was seen is remembered for the whole
//! battle: what was there before isn't a new operator.
//!
//! The skill bar turns orange while the skill runs. A skill that's over at
//! once never shows orange: its bar just drops from full to empty.
//!
//! On a phone the app's own panel is part of the picture and can lie over an
//! operator's bars ([`Skills::cover`]): nothing is read under it. A member
//! whose bars don't show soon after it's placed may be under there, so the
//! panel is asked out of the way while they're waited for
//! ([`Skills::looking`]). What comes out from under it may have been there
//! long before, though: such bars are the member's only if no others came
//! out with them.
//!
//! Readings are counted, not timed: the numbers below suit about ten
//! readings a second.

use crate::deploys::Change;
use crate::field::{FieldBar, SkillBar, BAR_HEIGHT, BAR_WIDTH};
use crate::frame::Rect;

/// Readings in a row bars must show on, in one place, before they count.
/// The view swings back for a moment after an operator is placed or
/// deselected, and effects can look like a bar for a frame.
pub const STATION_FRAMES: u32 = 3;

/// Readings a change in a skill bar must hold before it counts.
pub const CONFIRM_FRAMES: u32 = 2;

/// How full the health bar of a newly placed operator must have been.
/// Operators arrive with full health; scraps of scenery are mostly shorter.
const NEW_HEALTH: f64 = 0.85;

/// How far bars may sit from where they were and still be the same ones, in
/// pixels on a 1920x1080 screen. The screen shakes on heavy hits.
const SAME_PLACE: f64 = 6.0;

/// How many readings after the deploy bar reports an operator its bars are
/// still waited for: they can be hidden for a moment when it lands.
const WAIT: u64 = 30;

/// Readings a placed member's bars are waited for before the panel is asked
/// out of the way: mostly they're there already, or show a reading later.
const LOOK_AFTER: u64 = 4;

/// Bars first seen within this many readings of the panel leaving their
/// place came out from under it.
const LIFTED: u64 = 10;
/// How many places the panel left are remembered: it's dragged in small
/// steps, several between two readings.
const LIFTS: usize = 16;

/// Sightings such bars need before a member gets them: others may come out
/// a reading or two later, and then there's no telling whose are whose.
const UNCOVERED_FRAMES: u32 = 6;

/// A skill that was on when the panel came over its bar counts for this many
/// readings more. After that it isn't known whether it's still on.
const COVERED: u32 = 20;

/// How soon after the screen is back to normal a newly placed operator's
/// bars show, in readings.
const SETTLE: u64 = 6;

/// Readings after the screen is back during which the view may still be
/// swinging, so that bars aren't where they belong.
const SWING: u64 = 2;

/// Readings at the start during which bars found count as already there.
const WARM_UP: u64 = 5;

/// A unit's bars that were gone for this many readings and come back right
/// after the screen was dimmed may be a new operator placed where the other
/// one stood.
const STALE: u64 = 30;

/// How many of the latest times the screen came back are remembered.
const REMEMBERED: usize = 64;

/// Two game pictures whose width-to-height ratios differ by no more than
/// this part have the same shape: one is the other, resized.
const SAME_SHAPE: f64 = 0.01;

/// A charging skill bar at least this full is ready, or about to be.
const FULL: f64 = 0.9;
/// A skill bar no fuller than this has just been emptied.
const EMPTY: f64 = 0.25;

/// A squad member's skill starting or ending, by index into the squad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillChange {
    Started(usize),
    Ended(usize),
    /// It can't be seen any more whether the skill is on.
    Lost(usize),
    /// A skill that was [`SkillChange::Lost`] is still on.
    Found(usize),
}

/// A place where bars were found: an operator's, or scenery that looks
/// like one.
#[derive(Clone, Debug)]
struct Station {
    x: f64,
    y: f64,
    /// Sightings so far: it counts from [`STATION_FRAMES`], which must come
    /// in a row but for the moment the view swings back.
    sightings: u32,
    /// The reading the bars appeared on.
    born: u64,
    last_seen: u64,
    /// The fullest the health bar has been since it appeared.
    peak: f64,
    /// A skill bar's colours showed under it: it's really a unit.
    unit: bool,
    /// They came out from under the panel: how long they've been there
    /// isn't known.
    uncovered: bool,
    /// Readings the panel lay over the place since the bars last showed:
    /// whether they were there meanwhile isn't known.
    hidden: u64,
    member: Option<usize>,
    skill: SkillState,
    /// Bars seen here while the member's card was back in the deploy bar:
    /// someone else's, kept apart until the member's leaving is reported.
    held: Option<Box<Station>>,
}

/// What a skill bar has shown so far.
#[derive(Clone, Copy, Debug, Default)]
struct SkillState {
    /// The bar is orange.
    active: bool,
    /// Readings in a row that disagree with `active`.
    pending: u32,
    /// The bar was full when last read while charging.
    full: bool,
    /// Readings in a row that show it emptied after being full.
    emptied: u32,
    /// Readings in a row with the panel over the bars.
    covered: u32,
    /// It was on when the panel came over the bars, and has been given up.
    lost: bool,
}

impl Station {
    /// Bars first seen at (`x`, `y`) on reading `now`, not sighted yet.
    fn new(x: f64, y: f64, now: u64) -> Self {
        Self {
            x,
            y,
            sightings: 0,
            born: now,
            last_seen: now,
            peak: 0.0,
            unit: false,
            uncovered: false,
            hidden: 0,
            member: None,
            skill: SkillState::default(),
            held: None,
        }
    }

    fn counts(&self) -> bool {
        self.sightings >= STATION_FRAMES
    }

    /// One sighting of the bars: how full the health bar is, and what the
    /// skill bar shows.
    fn sight(&mut self, now: u64, bar: &FieldBar) -> Vec<SkillChange> {
        self.sightings += 1;
        self.last_seen = now;
        self.hidden = 0;
        self.peak = self.peak.max(bar.health);
        self.read(bar.skill)
    }
}

/// A member the deploy bar reported placed, not matched to bars yet.
#[derive(Clone, Copy, Debug)]
struct Waiting {
    member: usize,
    /// The reading its card was last seen in the deploy bar on.
    after: u64,
    /// The reading the deploy bar reported it on.
    placed: u64,
}

#[derive(Default)]
pub struct Skills {
    stations: Vec<Station>,
    waiting: Vec<Waiting>,
    /// Members on the field whose bars weren't found in time.
    lost: Vec<usize>,
    /// Where the app's own panel hides the picture.
    cover: Option<Rect>,
    /// Where it hid it until a moment ago, each with the last reading it
    /// did.
    lifted: Vec<(Rect, u64)>,
    /// The HUD's size on the last reading.
    scale: f64,
    reading: u64,
    /// The field couldn't be read since the last reading.
    dimmed: bool,
    /// The first reading after each time the field couldn't be read, oldest
    /// first.
    resumed: Vec<u64>,
}

impl Skills {
    pub fn new() -> Self {
        Self::default()
    }

    /// Squad members whose bars are being followed, each with where its
    /// bars are in the frame.
    pub fn followed(&self) -> impl Iterator<Item = (usize, (usize, usize))> + '_ {
        self.stations.iter().filter_map(|s| Some((s.member?, (s.x as usize, s.y as usize))))
    }

    /// The same, with all the room the bars take up in the frame.
    pub fn places(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        self.stations.iter().filter_map(|s| Some((s.member?, self.place(s.x, s.y))))
    }

    /// A followed skill bar looks different from before, but not yet for long
    /// enough to be sure: the next reading decides.
    pub fn changing(&self) -> bool {
        self.stations.iter().any(|s| s.member.is_some() && s.last_seen == self.reading && (s.skill.pending > 0 || s.skill.emptied > 0))
    }

    /// Tells where the app's own panel is in the picture, if it shows.
    pub fn cover(&mut self, cover: Option<Rect>) {
        if let Some(before) = self.cover.filter(|_| cover != self.cover) {
            let now = self.reading;
            self.lifted.retain(|&(_, at)| now - at <= LIFTED);
            if self.lifted.len() == LIFTS {
                self.lifted.remove(0);
            }
            self.lifted.push((before, now));
        }
        self.cover = cover;
    }

    /// A member was placed a moment ago and its bars still haven't shown:
    /// they may be under the panel, which should go until they're found.
    pub fn looking(&self) -> bool {
        self.waiting.iter().any(|w| self.reading.saturating_sub(w.placed) >= LOOK_AFTER)
    }

    /// Members on the field whose skills can't be seen: their bars were
    /// never found, or are under the panel now.
    pub fn unseen(&self) -> impl Iterator<Item = usize> + '_ {
        let covered = self.stations.iter().filter(|s| self.under_cover(s.x, s.y)).filter_map(|s| s.member);
        self.lost.iter().copied().chain(covered)
    }

    /// The room a pair of bars at (`x`, `y`) takes up in the frame.
    fn place(&self, x: f64, y: f64) -> Rect {
        let size = |v: f64| (v * self.scale).ceil() as usize;
        Rect { x: x as usize, y: y as usize, w: size(BAR_WIDTH), h: size(2.0 * BAR_HEIGHT) }
    }

    fn under_cover(&self, x: f64, y: f64) -> bool {
        self.cover.is_some_and(|cover| cover.meets(&self.place(x, y)))
    }

    /// The panel lay over this place until a moment ago.
    fn came_out(&self, x: f64, y: f64) -> bool {
        self.lifted.iter().any(|(cover, at)| self.reading - at <= LIFTED && cover.meets(&self.place(x, y)))
    }

    /// How many of the followed members' bars showed on the last reading.
    pub fn in_sight(&self) -> usize {
        self.stations.iter().filter(|s| s.member.is_some() && s.last_seen == self.reading).count()
    }

    /// The game's picture went from `from` to `to` in the frame: its window
    /// was resized. Bars are known by where they are, so their places move
    /// along. If the picture changed its shape too, the game lays the field
    /// out anew and nothing can be followed across: skills that were on are
    /// reported lost, and so are the members until they're placed again.
    pub fn moved(&mut self, from: Rect, to: Rect) -> Vec<SkillChange> {
        let shape = |r: Rect| r.w as f64 / r.h.max(1) as f64;
        if (shape(from) - shape(to)).abs() <= SAME_SHAPE * shape(from) {
            let by = to.h as f64 / from.h.max(1) as f64;
            let place = |s: &mut Station| {
                s.x = to.x as f64 + (s.x - from.x as f64) * by;
                s.y = to.y as f64 + (s.y - from.y as f64) * by;
            };
            for station in &mut self.stations {
                place(station);
                if let Some(held) = &mut station.held {
                    place(held);
                }
            }
            return Vec::new();
        }
        let ended = self.stations.iter().filter(|s| s.skill.active).filter_map(|s| s.member).map(SkillChange::Lost).collect();
        // Nothing says any more whose bars are whose.
        let gone = self.stations.iter().filter_map(|s| s.member).chain(self.waiting.iter().map(|w| w.member));
        self.lost.extend(gone);
        self.stations.clear();
        self.waiting.clear();
        ended
    }

    /// Notes that the field can't be read on this frame: the screen is
    /// dimmed for an operator being selected or placed, the game is paused,
    /// or no battle shows.
    pub fn pause(&mut self) {
        self.dimmed = true;
    }

    /// Takes the bars read from one frame and the deploys and retreats the
    /// deploy bar reported on it, and returns the skill changes they show.
    ///
    /// `in_bar` lists the members whose card is in the deploy bar on this
    /// frame: they aren't on the field, so bars where theirs were belong to
    /// someone else by now. `scale` is the HUD size relative to a 1920x1080
    /// screen.
    pub fn update(
        &mut self,
        bars: &[FieldBar],
        changes: &[Change],
        in_bar: &[usize],
        scale: f64,
    ) -> Vec<SkillChange> {
        self.reading += 1;
        self.scale = scale;
        let now = self.reading;
        if std::mem::take(&mut self.dimmed) {
            self.resumed.push(now);
            if self.resumed.len() > REMEMBERED {
                self.resumed.remove(0);
            }
        }
        // Readings since the screen came back, this one included, if it was
        // ever dimmed.
        let back = self.resumed.last().copied();
        let since = back.map(|r| now - r + 1);
        let settling = since.is_some_and(|n| n <= SETTLE);
        let swinging = since.is_some_and(|n| n <= SWING);
        let mut out = Vec::new();

        for &change in changes {
            match change {
                Change::Deployed { member, unseen } => {
                    self.release(member, now);
                    self.waiting.push(Waiting { member, after: now.saturating_sub(unseen), placed: now });
                }
                Change::Retreated(m) => self.release(m, now),
            }
        }

        let (near, width) = (SAME_PLACE * scale, BAR_WIDTH * scale);
        let mut seen = vec![false; self.stations.len()];
        for bar in bars {
            let (x, y) = (bar.x as f64, bar.y as f64);
            // What shows where the panel is was drawn by the panel, or is
            // the end of a bar that sticks out from under it.
            if self.under_cover(x, y) {
                continue;
            }
            let same_row = |s: &Station| (s.y - y).abs() <= near;
            if let Some(i) = self.stations.iter().position(|s| same_row(s) && (s.x - x).abs() <= near) {
                if seen[i] {
                    continue;
                }
                let station = &mut self.stations[i];
                if station.member.is_some_and(|m| in_bar.contains(&m)) {
                    // The member this place belongs to is back in the deploy
                    // bar: these are the bars of whoever was placed here
                    // after it. They're followed apart, and take the place
                    // over once the member's leaving is reported.
                    if !station.held.as_ref().is_some_and(|held| held.last_seen + 1 >= now) {
                        station.held = Some(Box::new(Station::new(station.x, station.y, now)));
                    }
                    if let Some(held) = &mut station.held {
                        held.sight(now, bar);
                    }
                    seen[i] = true;
                    continue;
                }
                station.held = None;
                seen[i] = true;
                let came_out = self.came_out(x, y);
                let station = &mut self.stations[i];
                let left = station.counts() && station.unit && station.member.is_none();
                // How long the place was seen to be empty. Under the panel
                // the unit may have stood there all along.
                let empty_for = (now - station.last_seen).saturating_sub(station.hidden);
                if left && empty_for >= STALE && (settling || came_out) && bar.health >= NEW_HEALTH {
                    // The unit that stood here left a while ago: this is
                    // another one.
                    (station.born, station.peak, station.skill) = (now, 0.0, SkillState::default());
                    (station.sightings, station.uncovered) = (0, came_out);
                }
                out.extend(station.sight(now, bar));
            } else if let Some(i) = self.stations.iter().position(|s| {
                // A piece of a known operator's bar whose left end is hidden.
                let end = x + bar.health * width;
                s.counts() && s.peak >= NEW_HEALTH && same_row(s) && x > s.x && end <= s.x + width + near
            }) {
                // Still there, but the skill bar can't be measured from here.
                seen[i] = true;
                self.stations[i].last_seen = now;
            } else {
                let mut station = Station::new(x, y, now);
                station.uncovered = self.came_out(x, y);
                station.sight(now, bar);
                self.stations.push(station);
                seen.push(true);
            }
        }
        // What didn't stay put was an effect, or the view still moving.
        // Bars seen just before the screen was dimmed aren't given up while
        // the view swings back. Everything that counted is remembered for
        // good.
        let through_swing = |s: &Station| swinging && back.is_some_and(|r| s.last_seen + 1 >= r);
        self.stations.retain(|s| s.counts() || s.last_seen == now || through_swing(s));

        // What the panel lies over can't be read.
        for i in 0..self.stations.len() {
            let covered = self.under_cover(self.stations[i].x, self.stations[i].y);
            let s = &mut self.stations[i];
            s.skill.covered = if covered { s.skill.covered + 1 } else { 0 };
            s.hidden += u64::from(covered && s.last_seen != now);
            if s.skill.covered >= COVERED && std::mem::take(&mut s.skill.active) {
                s.skill = SkillState { covered: s.skill.covered, lost: true, ..SkillState::default() };
                out.extend(s.member.map(SkillChange::Lost));
            }
        }

        // Match members just placed with the bars that appeared for them:
        // the first one placed first.
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.sort_by_key(|w| w.after);
        for w in waiting {
            let resumed = &self.resumed;
            // The start of the stretch of play a reading belongs to.
            let stretch = |reading: u64| resumed.iter().rev().copied().find(|&r| r <= reading);
            let dimmed_since = resumed.iter().any(|&r| r > w.after && r <= w.placed);
            let theirs = |s: &Station| {
                let new = s.counts()
                    && s.member.is_none()
                    && s.peak >= NEW_HEALTH
                    && s.born > WARM_UP
                    && s.born > w.after
                    && now - s.last_seen <= 2;
                // Bars from under the panel show when it goes, whatever the
                // screen did since they were placed.
                new && s.uncovered
                    || new && match stretch(s.born).filter(|&r| r > w.after) {
                    // The screen was dimmed after the card was last seen and
                    // before these bars showed: that was the operator being
                    // placed, if the report came after it, and then bars
                    // from before the report showed early in that stretch.
                    Some(r) => r <= w.placed && (s.born >= w.placed || s.born - r < SETTLE),
                    // No dimming before these bars. They're the operator's
                    // only if it was placed without any.
                    None => !dimmed_since,
                }
            };
            let new = || self.stations.iter().enumerate().filter(|(_, s)| theirs(s));
            // Bars that came out from under the panel are as new as they
            // look only if they came out alone, and stay alone for a while.
            let alone = |s: &Station| {
                let others = |o: &&Station| o.uncovered && o.member.is_none() && o.peak >= NEW_HEALTH && o.born > w.after;
                s.sightings >= UNCOVERED_FRAMES && self.stations.iter().filter(others).count() == 1
            };
            let first = new().filter(|(_, s)| !s.uncovered).min_by_key(|(_, s)| s.born);
            let first = first.or_else(|| new().find(|(_, s)| s.uncovered && alone(s)));
            match first.map(|(i, _)| i) {
                Some(i) => {
                    let station = &mut self.stations[i];
                    station.member = Some(w.member);
                    if station.skill.active {
                        out.push(SkillChange::Started(w.member));
                    }
                }
                None if now - w.placed < WAIT => self.waiting.push(w),
                None => self.lost.push(w.member),
            }
        }
        out
    }

    /// Stops following a member's bars: they left the field. Bars seen in
    /// their place since the member's card was back in the deploy bar take
    /// the place over, as nobody's yet.
    fn release(&mut self, member: usize, now: u64) {
        for station in &mut self.stations {
            if station.member == Some(member) {
                if let Some(held) = station.held.take().filter(|held| held.last_seen + 1 >= now) {
                    *station = *held;
                }
            }
        }
        self.stations.retain(|s| s.member != Some(member));
        self.waiting.retain(|w| w.member != member);
        self.lost.retain(|&m| m != member);
    }
}

impl Station {
    /// Takes one reading of the skill bar and returns the change it
    /// confirms, if the bars are a squad member's.
    fn read(&mut self, bar: SkillBar) -> Vec<SkillChange> {
        let mut out = Vec::new();
        let member = self.member;
        let mut report = |change: fn(usize) -> SkillChange| out.extend(member.map(change));
        let skill = &mut self.skill;
        match bar {
            SkillBar::Unclear => {}
            SkillBar::Active(_) => {
                self.unit = true;
                skill.emptied = 0;
                if skill.active {
                    skill.pending = 0;
                } else {
                    skill.pending += 1;
                    if skill.pending >= CONFIRM_FRAMES {
                        let change = if skill.lost { SkillChange::Found } else { SkillChange::Started };
                        *skill = SkillState { active: true, ..SkillState::default() };
                        report(change);
                    }
                }
            }
            SkillBar::Charging(fill) => {
                self.unit |= fill > 0.0;
                skill.lost = false;
                if skill.active {
                    skill.pending += 1;
                    if skill.pending >= CONFIRM_FRAMES {
                        *skill = SkillState::default();
                        report(SkillChange::Ended);
                    }
                    return out;
                }
                skill.pending = 0;
                if fill >= FULL {
                    (skill.full, skill.emptied) = (true, 0);
                } else if fill > EMPTY {
                    // Filling up; a full bar never goes back to here.
                    (skill.full, skill.emptied) = (false, 0);
                } else if skill.full {
                    // Full, then empty with no orange in between: a skill
                    // that's over as soon as it's used.
                    skill.emptied += 1;
                    if skill.emptied >= CONFIRM_FRAMES {
                        (skill.full, skill.emptied) = (false, 0);
                        report(SkillChange::Started);
                        report(SkillChange::Ended);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SkillBar::{Active, Charging, Unclear};
    use SkillChange::{Ended, Found, Lost, Started};

    fn bars(x: usize, y: usize, health: f64, skill: SkillBar) -> FieldBar {
        FieldBar { x, y, health, skill }
    }

    /// Shows the same bars for a number of readings.
    fn show(skills: &mut Skills, bars: &[FieldBar], readings: usize) -> Vec<SkillChange> {
        (0..readings).flat_map(|_| skills.update(bars, &[], &[], 1.0)).collect()
    }

    /// One reading on which the deploy bar reports a member placed, having
    /// last seen its card `unseen` readings ago.
    fn report(skills: &mut Skills, bars: &[FieldBar], member: usize, unseen: u64) -> Vec<SkillChange> {
        skills.update(bars, &[Change::Deployed { member, unseen }], &[], 1.0)
    }

    fn orange(bar: FieldBar) -> FieldBar {
        FieldBar { skill: Active(1.0), ..bar }
    }

    fn followed(skills: &Skills) -> Vec<usize> {
        skills.followed().map(|(member, _)| member).collect()
    }

    /// A battle under way (ten readings) with one unit of no one in the
    /// squad on the field.
    fn started(skills: &mut Skills) -> FieldBar {
        let other = bars(100, 100, 1.0, Charging(0.4));
        assert!(show(skills, &[other], 10).is_empty());
        other
    }

    /// Places squad member 0 by hand: the screen dims, its bars show at
    /// (300, 200) as soon as it's back, and the deploy bar reports it three
    /// readings later.
    fn place(skills: &mut Skills, other: FieldBar, skill: SkillBar) -> (FieldBar, Vec<SkillChange>) {
        let own = bars(300, 200, 1.0, skill);
        skills.pause();
        let mut out = show(skills, &[other, own], 3);
        out.extend(report(skills, &[other, own], 0, 4));
        (own, out)
    }

    #[test]
    fn a_placed_operator_gets_the_new_bars() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, out) = place(&mut skills, other, Charging(0.2));
        assert!(out.is_empty());
        assert_eq!(followed(&skills), vec![0]);
        // Its skill starts, drains and ends.
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), vec![Started(0)]);
        let draining = FieldBar { skill: Active(0.3), ..own };
        assert!(show(&mut skills, &[other, draining], 5).is_empty());
        let over = FieldBar { skill: Charging(0.0), ..own };
        assert_eq!(show(&mut skills, &[other, over], 3), vec![Ended(0)]);
    }

    #[test]
    fn the_skill_of_a_unit_outside_the_squad_is_not_reported() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(0.2));
        assert!(show(&mut skills, &[orange(other), own], 5).is_empty());
    }

    #[test]
    fn bars_that_were_there_already_are_not_taken() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // The deploy bar reports a member, but no new bars ever show.
        skills.pause();
        report(&mut skills, &[other], 0, 1);
        assert!(show(&mut skills, &[orange(other)], 60).is_empty());
        assert!(followed(&skills).is_empty());
    }

    #[test]
    fn bars_that_showed_before_the_card_went_are_not_taken() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // A unit that was hidden comes into view in the middle of play,
        // while the member's card is still in the deploy bar.
        let hidden = bars(700, 400, 1.0, Charging(0.5));
        show(&mut skills, &[other], 20);
        show(&mut skills, &[other, hidden], 5);
        report(&mut skills, &[other, hidden], 0, 2);
        assert!(show(&mut skills, &[other, orange(hidden)], 5).is_empty());
        assert!(followed(&skills).is_empty());
    }

    #[test]
    fn bars_showing_long_after_the_screen_came_back_are_not_taken() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // A member is placed, but its bars don't show and the report is
        // held up. Meanwhile a hidden unit comes into view.
        skills.pause();
        show(&mut skills, &[other], 10);
        let hidden = bars(700, 400, 1.0, Charging(0.5));
        show(&mut skills, &[other, hidden], 3);
        report(&mut skills, &[other, hidden], 0, 14);
        assert!(show(&mut skills, &[other, orange(hidden)], 5).is_empty());
        assert!(followed(&skills).is_empty());
    }

    #[test]
    fn bars_showing_before_the_screen_was_dimmed_are_not_taken() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        show(&mut skills, &[other], 5);
        // The member's card stops being seen (something covers it), then a
        // hidden unit comes into view, and only then is the member placed.
        let hidden = bars(700, 400, 1.0, Charging(0.5));
        show(&mut skills, &[other, hidden], 5);
        let own = bars(300, 200, 1.0, Charging(0.0));
        skills.pause();
        show(&mut skills, &[other, hidden, own], 3);
        report(&mut skills, &[other, hidden, own], 0, 9);
        assert!(show(&mut skills, &[other, orange(hidden), own], 3).is_empty());
        assert_eq!(show(&mut skills, &[other, hidden, orange(own)], 3), vec![Started(0)]);
    }

    #[test]
    fn an_operator_placed_with_no_dimming_is_matched() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        show(&mut skills, &[other], 20);
        // Auto-deploy: the card goes and the bars show, with the screen as
        // it was.
        let own = bars(300, 200, 1.0, Charging(0.0));
        show(&mut skills, &[other, own], 3);
        report(&mut skills, &[other, own], 0, 4);
        assert_eq!(followed(&skills), vec![0]);
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), vec![Started(0)]);
    }

    #[test]
    fn bars_hidden_at_first_are_matched_when_they_show() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        skills.pause();
        report(&mut skills, &[other], 0, 1);
        show(&mut skills, &[other], 5);
        // The skill is already running by the time the bars are matched.
        let own = bars(300, 200, 1.0, Active(1.0));
        assert_eq!(show(&mut skills, &[other, own], 5), vec![Started(0)]);
    }

    #[test]
    fn a_member_still_waiting_leaves_the_next_operators_bars_alone() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // Member 0 is placed, but its bars never show.
        skills.pause();
        show(&mut skills, &[other], 3);
        report(&mut skills, &[other], 0, 4);
        show(&mut skills, &[other], 10);
        // Member 1 is placed: the bars that show now are its own.
        let second = bars(300, 200, 1.0, Charging(0.0));
        skills.pause();
        show(&mut skills, &[other, second], 3);
        assert!(followed(&skills).is_empty());
        report(&mut skills, &[other, second], 1, 4);
        assert_eq!(followed(&skills), vec![1]);
        assert_eq!(show(&mut skills, &[other, orange(second)], 3), vec![Started(1)]);
    }

    #[test]
    fn bars_of_a_unit_placed_just_before_are_not_taken() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // A summon is placed: no report ever comes for it.
        let summon = bars(500, 300, 1.0, Charging(0.0));
        skills.pause();
        show(&mut skills, &[other, summon], 10);
        // A second later member 0 is placed. The view swings for a reading,
        // so its bars show a reading later than the summon's did.
        let own = bars(300, 200, 1.0, Charging(0.0));
        skills.pause();
        show(&mut skills, &[other, summon], 1);
        show(&mut skills, &[other, summon, own], 3);
        report(&mut skills, &[other, summon, own], 0, 5);
        assert!(show(&mut skills, &[other, orange(summon), own], 3).is_empty());
        assert_eq!(show(&mut skills, &[other, summon, orange(own)], 3), vec![Started(0)]);
    }

    #[test]
    fn a_report_before_the_bars_count_waits_for_them() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let summon = bars(500, 300, 1.0, Charging(0.0));
        skills.pause();
        show(&mut skills, &[other, summon], 10);
        // Member 0's bars have shown on two readings when it's reported.
        let own = bars(300, 200, 1.0, Charging(0.0));
        skills.pause();
        show(&mut skills, &[other, summon], 1);
        show(&mut skills, &[other, summon, own], 1);
        report(&mut skills, &[other, summon, own], 0, 3);
        assert!(followed(&skills).is_empty());
        show(&mut skills, &[other, summon, own], 1);
        assert_eq!(followed(&skills), vec![0]);
        assert_eq!(show(&mut skills, &[other, summon, orange(own)], 3), vec![Started(0)]);
    }

    #[test]
    fn operators_placed_one_after_another_each_get_their_own() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let first = bars(300, 200, 1.0, Charging(0.0));
        let second = bars(600, 400, 1.0, Charging(0.0));
        // Member 0 is placed, and two readings later the player is already
        // dragging member 1 out.
        skills.pause();
        show(&mut skills, &[other, first], 2);
        skills.pause();
        show(&mut skills, &[other], 1);
        show(&mut skills, &[other, second, first], 3);
        // The deploy bar reports both at once, the later one first.
        let both = [Change::Deployed { member: 1, unseen: 5 }, Change::Deployed { member: 0, unseen: 7 }];
        skills.update(&[other, second, first], &both, &[], 1.0);
        assert_eq!(show(&mut skills, &[other, orange(first), second], 3), vec![Started(0)]);
        assert_eq!(show(&mut skills, &[other, orange(first), orange(second)], 3), vec![Started(1)]);
    }

    #[test]
    fn the_operator_whose_card_went_first_is_matched_first() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let first = bars(300, 200, 1.0, Charging(0.0));
        let second = bars(600, 400, 1.0, Charging(0.0));
        // Both cards were last seen before either operator's bars showed,
        // member 0's a reading earlier.
        skills.pause();
        show(&mut skills, &[other, first], 3);
        skills.pause();
        show(&mut skills, &[other, first, second], 3);
        let both = [Change::Deployed { member: 1, unseen: 7 }, Change::Deployed { member: 0, unseen: 8 }];
        skills.update(&[other, first, second], &both, &[], 1.0);
        assert_eq!(show(&mut skills, &[other, orange(first), second], 3), vec![Started(0)]);
        assert_eq!(show(&mut skills, &[other, orange(first), orange(second)], 3), vec![Started(1)]);
    }

    #[test]
    fn the_first_new_bars_since_the_card_went_are_the_operators() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // The operator's bars show, and two readings later so do those of
        // something it brought along.
        let own = bars(300, 200, 1.0, Charging(0.0));
        let later = bars(600, 400, 1.0, Charging(0.0));
        skills.pause();
        show(&mut skills, &[other, own], 2);
        show(&mut skills, &[other, later, own], 3);
        report(&mut skills, &[other, later, own], 0, 6);
        assert!(show(&mut skills, &[other, orange(later), own], 3).is_empty());
        assert_eq!(show(&mut skills, &[other, later, orange(own)], 3), vec![Started(0)]);
    }

    #[test]
    fn a_short_scrap_showing_with_the_operator_is_not_taken() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // Scenery never seen before lights up as the operator lands, but it
        // isn't as long as a full health bar.
        let scrap = bars(500, 300, 0.5, Unclear);
        let own = bars(300, 200, 1.0, Charging(0.0));
        skills.pause();
        show(&mut skills, &[other, scrap, own], 3);
        report(&mut skills, &[other, scrap, own], 0, 4);
        assert!(show(&mut skills, &[other, orange(scrap), own], 3).is_empty());
        assert_eq!(show(&mut skills, &[other, scrap, orange(own)], 3), vec![Started(0)]);
    }

    #[test]
    fn scenery_seen_before_is_not_taken_when_it_lights_up_again() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // A box edge that looks like a short bar now and then.
        let scenery = bars(500, 300, 0.6, Unclear);
        show(&mut skills, &[other, scenery], 5);
        show(&mut skills, &[other], 40);
        // It lights up, as long as a health bar this time, right as a
        // member is placed.
        let lit = FieldBar { health: 0.9, ..scenery };
        let own = bars(300, 200, 1.0, Charging(0.0));
        skills.pause();
        show(&mut skills, &[other, lit, own], 3);
        report(&mut skills, &[other, lit, own], 0, 4);
        assert!(show(&mut skills, &[other, orange(lit), own], 5).is_empty());
        assert_eq!(show(&mut skills, &[other, lit, orange(own)], 3), vec![Started(0)]);
    }

    #[test]
    fn an_operator_placed_where_another_stood_is_found() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // The other unit leaves; later a squad member is placed on its tile.
        show(&mut skills, &[], 40);
        skills.pause();
        let own = FieldBar { skill: Charging(0.0), ..other };
        show(&mut skills, &[own], 3);
        report(&mut skills, &[own], 0, 4);
        assert_eq!(show(&mut skills, &[orange(own)], 3), vec![Started(0)]);
    }

    #[test]
    fn the_view_swinging_back_makes_no_new_bars() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let own = bars(300, 200, 1.0, Charging(0.0));
        // On the first reading after the screen was dimmed every bar shows
        // off to the side, and the deploy bar reports the member already.
        let swung = |bar: FieldBar| FieldBar { x: bar.x + 40, y: bar.y + 3, ..bar };
        skills.pause();
        report(&mut skills, &[swung(other), swung(own)], 0, 1);
        assert!(followed(&skills).is_empty());
        show(&mut skills, &[other, own], 3);
        assert_eq!(followed(&skills), vec![0]);
        assert!(show(&mut skills, &[orange(other), own], 3).is_empty());
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), vec![Started(0)]);
    }

    #[test]
    fn a_skill_over_at_once_is_reported_as_started_and_ended() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(0.5));
        let full = FieldBar { skill: Charging(1.0), ..own };
        assert!(show(&mut skills, &[other, full], 5).is_empty());
        let emptied = FieldBar { skill: Charging(0.0), ..own };
        assert_eq!(show(&mut skills, &[other, emptied], 5), vec![Started(0), Ended(0)]);
    }

    #[test]
    fn a_skill_running_when_the_bars_are_matched_is_reported() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (_, out) = place(&mut skills, other, Active(1.0));
        assert_eq!(out, vec![Started(0)]);
    }

    #[test]
    fn odd_readings_change_nothing() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(0.5));
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), vec![Started(0)]);
        // Covered for a while, one stray reading, then gone from view.
        let covered = FieldBar { skill: Unclear, ..own };
        assert!(show(&mut skills, &[other, covered], 10).is_empty());
        let stray = FieldBar { skill: Charging(0.0), ..own };
        assert!(show(&mut skills, &[other, stray], 1).is_empty());
        assert!(show(&mut skills, &[other, orange(own)], 2).is_empty());
        assert!(show(&mut skills, &[other], 50).is_empty());
        assert_eq!(followed(&skills), vec![0]);
    }

    #[test]
    fn retreating_stops_following() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(0.5));
        assert!(skills.update(&[other, own], &[Change::Retreated(0)], &[], 1.0).is_empty());
        assert!(followed(&skills).is_empty());
        assert!(show(&mut skills, &[other, orange(own)], 5).is_empty());
    }

    #[test]
    fn an_operator_placed_where_a_member_just_stood_gets_the_place() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // Member 0 stands at (300, 200) with its skill ready.
        let (own, _) = place(&mut skills, other, Charging(1.0));
        show(&mut skills, &[other, own], 5);
        // It is retreated and member 1 is dropped on the same tile before
        // the screen is back. Member 0's card is in the bar again at once,
        // but its leaving is only reported two readings later.
        let newcomer = FieldBar { skill: Charging(0.0), ..own };
        skills.pause();
        for _ in 0..2 {
            assert!(skills.update(&[other, newcomer], &[], &[0], 1.0).is_empty());
        }
        let both = [Change::Retreated(0), Change::Deployed { member: 1, unseen: 3 }];
        assert!(skills.update(&[other, newcomer], &both, &[0], 1.0).is_empty());
        assert!(skills.update(&[other, newcomer], &[], &[0], 1.0).is_empty());
        assert!(skills.update(&[other, newcomer], &[], &[0], 1.0).is_empty());
        assert_eq!(followed(&skills), vec![1]);
        assert_eq!(show(&mut skills, &[other, orange(newcomer)], 3), vec![Started(1)]);
    }

    #[test]
    fn bars_on_a_tile_just_freed_keep_their_place_in_line() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(0.5));
        show(&mut skills, &[other, own], 5);
        // Member 0 is retreated and member 1 dropped on its tile. A reading
        // later member 2 is placed somewhere else, and the deploy bar only
        // reports all of it together, much later.
        let on_tile = FieldBar { skill: Charging(0.0), ..own };
        let elsewhere = bars(600, 400, 1.0, Charging(0.0));
        skills.pause();
        skills.update(&[other, on_tile], &[], &[0], 1.0);
        skills.pause();
        for _ in 0..14 {
            assert!(skills.update(&[other, elsewhere, on_tile], &[], &[0], 1.0).is_empty());
        }
        let all = [
            Change::Retreated(0),
            Change::Deployed { member: 2, unseen: 15 },
            Change::Deployed { member: 1, unseen: 16 },
        ];
        skills.update(&[other, elsewhere, on_tile], &all, &[], 1.0);
        show(&mut skills, &[other, elsewhere, on_tile], 2);
        assert_eq!(show(&mut skills, &[other, elsewhere, orange(on_tile)], 3), vec![Started(1)]);
        assert_eq!(show(&mut skills, &[other, orange(elsewhere), orange(on_tile)], 3), vec![Started(2)]);
    }

    #[test]
    fn a_newcomer_hit_before_its_report_is_still_followed() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(0.5));
        // Member 1 lands on the tile member 0 just left with full health,
        // and has lost some of it by the time the deploy bar reports it.
        let landed = FieldBar { skill: Charging(0.0), ..own };
        let hit = FieldBar { health: 0.8, ..landed };
        skills.pause();
        skills.update(&[other, landed], &[], &[0], 1.0);
        skills.update(&[other, hit], &[], &[0], 1.0);
        let both = [Change::Retreated(0), Change::Deployed { member: 1, unseen: 3 }];
        skills.update(&[other, hit], &both, &[0], 1.0);
        show(&mut skills, &[other, hit], 2);
        assert_eq!(followed(&skills), vec![1]);
        assert_eq!(show(&mut skills, &[other, orange(hit)], 3), vec![Started(1)]);
    }

    #[test]
    fn bars_reported_late_on_a_tile_just_freed_are_still_matched() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(0.5));
        // The swap is only reported long after the screen came back.
        let newcomer = FieldBar { skill: Charging(0.0), ..own };
        skills.pause();
        for _ in 0..12 {
            assert!(skills.update(&[other, newcomer], &[], &[0], 1.0).is_empty());
        }
        let both = [Change::Retreated(0), Change::Deployed { member: 1, unseen: 13 }];
        skills.update(&[other, newcomer], &both, &[0], 1.0);
        show(&mut skills, &[other, newcomer], 2);
        assert_eq!(followed(&skills), vec![1]);
    }

    #[test]
    fn followed_bars_in_sight_are_counted() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        assert_eq!(skills.in_sight(), 0, "bars of no one in the squad don't count");
        let (own, _) = place(&mut skills, other, Charging(0.2));
        assert_eq!(followed(&skills), [0]);
        assert_eq!(skills.in_sight(), 1);
        // Its bars are gone from view on the next reading.
        show(&mut skills, &[other], 1);
        assert_eq!((followed(&skills), skills.in_sight()), (vec![0], 0));
        show(&mut skills, &[other, own], 1);
        assert_eq!(skills.in_sight(), 1);
    }

    #[test]
    fn bars_are_followed_through_a_resized_picture() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (_, out) = place(&mut skills, other, Charging(1.0));
        assert!(out.is_empty());
        // The window goes from 1920x1080 to 1280x720, with a bar of 12 black
        // rows above the game: everything is two thirds the size.
        let (from, to) = (Rect { x: 0, y: 0, w: 1920, h: 1080 }, Rect { x: 0, y: 12, w: 1280, h: 720 });
        assert!(skills.moved(from, to).is_empty());
        assert_eq!(followed(&skills), [0]);
        let small = |skill| [bars(67, 79, 1.0, Charging(0.4)), bars(200, 145, 1.0, skill)];
        let seen = |skills: &mut Skills, skill, readings| -> Vec<SkillChange> {
            (0..readings).flat_map(|_| skills.update(&small(skill), &[], &[], 2.0 / 3.0)).collect()
        };
        // The same operator at its new place: its skill is still followed.
        assert_eq!(seen(&mut skills, orange(bars(0, 0, 1.0, Unclear)).skill, 3), [Started(0)]);
        assert_eq!(skills.in_sight(), 1);
        assert_eq!(seen(&mut skills, Charging(0.0), 3), [Ended(0)]);
    }

    #[test]
    fn a_picture_that_changes_shape_ends_what_was_followed() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(1.0));
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), [Started(0)]);
        // From 16:9 to 4:3: the game lays the field out anew.
        let (from, to) = (Rect { x: 0, y: 0, w: 1920, h: 1080 }, Rect { x: 0, y: 0, w: 1440, h: 1080 });
        assert_eq!(skills.moved(from, to), [Lost(0)], "the skill can't be watched any more");
        assert_eq!(skills.unseen().collect::<Vec<_>>(), [0], "it has to be placed again");
        assert!(followed(&skills).is_empty());
        // Whatever shows afterwards is nobody's, and nothing is reported.
        assert!(show(&mut skills, &[bars(500, 300, 1.0, Active(0.5))], 5).is_empty());
        assert_eq!(skills.in_sight(), 0);
    }

    /// The panel, lying over where member 0's bars go in [`place`].
    const PANEL: Rect = Rect { x: 250, y: 150, w: 300, h: 200 };

    #[test]
    fn an_operator_placed_under_the_panel_is_found_once_it_steps_aside() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        skills.cover(Some(PANEL));
        // What's read where the panel lies is its own drawing: not bars.
        let own = bars(300, 200, 1.0, Charging(0.2));
        skills.pause();
        show(&mut skills, &[other, own], 3);
        report(&mut skills, &[other, own], 0, 4);
        assert!(followed(&skills).is_empty() && !skills.looking(), "it mostly shows a reading later");
        show(&mut skills, &[other, own], 4);
        assert!(skills.looking(), "the panel is asked out of the way");
        // The panel goes, and the bars that come out from under it, alone,
        // are the operator's.
        skills.cover(None);
        show(&mut skills, &[other, own], UNCOVERED_FRAMES as usize);
        assert_eq!((followed(&skills), skills.looking()), (vec![0], false));
        assert_eq!(skills.unseen().count(), 0);
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), [Started(0)]);
    }

    #[test]
    fn bars_that_were_under_the_panel_all_along_are_not_taken_for_it() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        skills.cover(Some(PANEL));
        // A summon stands under the panel; member 0 is placed under it too.
        let summon = bars(400, 300, 1.0, Charging(0.5));
        let own = bars(300, 200, 1.0, Charging(0.2));
        skills.pause();
        show(&mut skills, &[other, summon, own], 3);
        report(&mut skills, &[other, summon, own], 0, 4);
        show(&mut skills, &[other, summon, own], 4);
        skills.cover(None);
        // Two pairs of bars come out: there's no telling which is new.
        show(&mut skills, &[other, summon, own], WAIT as usize);
        assert!(followed(&skills).is_empty() && !skills.looking());
        assert_eq!(skills.unseen().collect::<Vec<_>>(), [0]);
        assert!(show(&mut skills, &[other, orange(summon), orange(own)], 5).is_empty());
    }

    #[test]
    fn an_operator_under_the_panel_is_found_though_the_screen_was_dimmed_since() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        skills.cover(Some(PANEL));
        let own = bars(300, 200, 1.0, Charging(0.2));
        skills.pause();
        show(&mut skills, &[other, own], 3);
        report(&mut skills, &[other, own], 0, 4);
        show(&mut skills, &[other, own], 2);
        // The player picks the next card before the panel is out of the way.
        skills.pause();
        show(&mut skills, &[other, own], 3);
        assert!(skills.looking());
        skills.cover(None);
        show(&mut skills, &[other, own], UNCOVERED_FRAMES as usize);
        assert_eq!(followed(&skills), [0]);
    }

    #[test]
    fn a_unit_long_under_the_panel_is_still_known_when_it_goes() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // The summon showed before the panel came over it, and stays under
        // it for longer than a place takes to count as left.
        let summon = bars(400, 300, 1.0, Charging(0.5));
        show(&mut skills, &[other, summon], 10);
        skills.cover(Some(PANEL));
        show(&mut skills, &[other], STALE as usize + 10);
        let own = bars(300, 200, 1.0, Charging(0.2));
        skills.pause();
        show(&mut skills, &[other], 3);
        report(&mut skills, &[other], 0, 4);
        show(&mut skills, &[other], 4);
        skills.cover(None);
        show(&mut skills, &[other, summon, own], UNCOVERED_FRAMES as usize);
        assert_eq!(skills.followed().collect::<Vec<_>>(), [(0, (300, 200))]);
    }

    #[test]
    fn everywhere_the_panel_lay_a_moment_ago_is_remembered() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        skills.cover(Some(PANEL));
        let summon = bars(400, 300, 1.0, Charging(0.5));
        let own = bars(300, 200, 1.0, Charging(0.2));
        skills.pause();
        show(&mut skills, &[other, summon, own], 3);
        report(&mut skills, &[other, summon, own], 0, 4);
        show(&mut skills, &[other, summon, own], 4);
        // Dragged away and then gone, between two readings.
        skills.cover(Some(Rect { x: 900, y: 600, w: 300, h: 200 }));
        skills.cover(None);
        // Both pairs came out from under it: there's no telling which is new.
        show(&mut skills, &[other, summon, own], WAIT as usize);
        assert!(followed(&skills).is_empty());
        assert_eq!(skills.unseen().collect::<Vec<_>>(), [0]);
    }

    #[test]
    fn what_was_seen_under_the_panel_before_is_known_the_next_time() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // The summon showed before the panel came over it.
        let summon = bars(400, 300, 1.0, Charging(0.5));
        show(&mut skills, &[other, summon], 10);
        skills.cover(Some(PANEL));
        let own = bars(300, 200, 1.0, Charging(0.2));
        skills.pause();
        show(&mut skills, &[other], 3);
        report(&mut skills, &[other], 0, 4);
        show(&mut skills, &[other], 4);
        skills.cover(None);
        show(&mut skills, &[other, summon, own], UNCOVERED_FRAMES as usize - 1);
        assert!(followed(&skills).is_empty(), "others may still come out");
        show(&mut skills, &[other, summon, own], 1);
        assert_eq!(skills.followed().collect::<Vec<_>>(), [(0, (300, 200))]);
    }

    #[test]
    fn bars_that_show_beside_the_panel_come_before_those_from_under_it() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        skills.cover(Some(PANEL));
        let summon = bars(400, 300, 1.0, Charging(0.5));
        skills.pause();
        show(&mut skills, &[other], 3);
        report(&mut skills, &[other], 0, 4);
        show(&mut skills, &[other], 4);
        skills.cover(None);
        // The summon comes out from under it; the operator's own bars show
        // a little later, away from where the panel was.
        show(&mut skills, &[other, summon], 2);
        let own = bars(700, 500, 1.0, Charging(0.2));
        show(&mut skills, &[other, summon, own], 3);
        assert_eq!(skills.followed().collect::<Vec<_>>(), [(0, (700, 500))]);
    }

    #[test]
    fn an_operator_placed_under_the_panel_where_another_stood_is_found() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        // A unit stood here, in sight, and left long ago.
        let before = bars(300, 200, 1.0, Charging(0.5));
        show(&mut skills, &[other, before], 10);
        show(&mut skills, &[other], STALE as usize);
        skills.cover(Some(PANEL));
        let own = bars(300, 200, 1.0, Charging(0.1));
        skills.pause();
        show(&mut skills, &[other], 3);
        report(&mut skills, &[other], 0, 4);
        show(&mut skills, &[other], 4);
        skills.cover(None);
        show(&mut skills, &[other, own], UNCOVERED_FRAMES as usize);
        assert_eq!(followed(&skills), [0]);
    }

    #[test]
    fn an_operator_whose_bars_never_show_is_told_apart() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        skills.pause();
        show(&mut skills, &[other], 3);
        report(&mut skills, &[other], 0, 4);
        show(&mut skills, &[other], WAIT as usize - 1);
        assert!(skills.looking() && skills.unseen().count() == 0);
        show(&mut skills, &[other], 1);
        assert!(!skills.looking(), "the panel may come back");
        assert_eq!(skills.unseen().collect::<Vec<_>>(), [0]);
        // Placed again, it gets another chance.
        skills.update(&[other], &[Change::Retreated(0)], &[0], 1.0);
        assert_eq!(skills.unseen().count(), 0);
    }

    #[test]
    fn a_skill_under_the_panel_is_given_up_and_taken_up_again() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(1.0));
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), [Started(0)]);
        // The panel comes over the bars: for a moment the skill counts on.
        skills.cover(Some(PANEL));
        assert!(show(&mut skills, &[other, orange(own)], COVERED as usize - 1).is_empty());
        assert_eq!(skills.unseen().collect::<Vec<_>>(), [0]);
        assert_eq!(show(&mut skills, &[other, orange(own)], 1), [Lost(0)]);
        assert!(show(&mut skills, &[other, orange(own)], 10).is_empty());
        // Still on when the panel is gone: it goes on, not starts.
        skills.cover(None);
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), [Found(0)]);
        assert_eq!(skills.unseen().count(), 0);
        assert_eq!(show(&mut skills, &[other, FieldBar { skill: Charging(0.0), ..own }], 3), [Ended(0)]);
    }

    #[test]
    fn a_skill_that_ended_under_the_panel_starts_anew_later() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(1.0));
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), [Started(0)]);
        skills.cover(Some(PANEL));
        assert_eq!(show(&mut skills, &[other], COVERED as usize + 5), [Lost(0)]);
        skills.cover(None);
        assert!(show(&mut skills, &[other, FieldBar { skill: Charging(0.3), ..own }], 3).is_empty());
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), [Started(0)]);
    }

    #[test]
    fn a_skill_that_started_under_the_panel_is_reported_when_it_shows() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(1.0));
        skills.cover(Some(PANEL));
        assert!(show(&mut skills, &[other, orange(own)], COVERED as usize + 5).is_empty());
        skills.cover(None);
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), [Started(0)]);
    }

    #[test]
    fn the_panel_passing_over_for_a_moment_changes_nothing() {
        let mut skills = Skills::new();
        let other = started(&mut skills);
        let (own, _) = place(&mut skills, other, Charging(1.0));
        assert_eq!(show(&mut skills, &[other, orange(own)], 3), [Started(0)]);
        skills.cover(Some(PANEL));
        assert!(show(&mut skills, &[other], COVERED as usize / 2).is_empty());
        skills.cover(None);
        assert!(show(&mut skills, &[other, orange(own)], 5).is_empty());
        assert_eq!(skills.places().collect::<Vec<_>>(), [(0, Rect { x: 300, y: 200, w: 112, h: 12 })]);
    }
}
