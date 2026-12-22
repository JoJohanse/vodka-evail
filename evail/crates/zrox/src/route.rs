//! A GPS route as a line through the world (2026-12-18): where on it the player is, the next turn,
//! and where the big arrows at its corners stand. Places on the line are told by the metres left to the goal, so a
//! place stays the same one while the player drives along. No calls into the game:
//! [`crate::Game::gps_route`] reads the route.

use alloc::vec::Vec;

use zrox_rt::math::{heading_of, look_direction, wrap_angle, Rotation, Vec3};

/// How far ahead a turn is looked for, metres.
pub(crate) const TURN_AHEAD: f32 = 1500.0;
/// Between the places looked at for a turn.
pub(crate) const STEP: f32 = 5.0;
/// The line's direction before and after a place is taken over this length.
pub(crate) const CHORD: f32 = 15.0;
/// The least change of direction that counts as a turn, degrees, over the whole bend.
const TURN_LEAST: f32 = 40.0;
/// How much the direction must change at one place for it to be looked at as a turn at all (a wide
/// bend, as on a motorway, never does).
const BEND_SEEN: f32 = 25.0;
/// The player is through a sharp turn this far past its middle.
const PAST: f32 = 8.0;
/// The points before a corner belong to it when they are this near, metres.
const CORNER: f32 = 25.0;
/// A turn of more degrees than this goes back: which way round is told by the side the way back is on,
/// at least so many metres off; where it is on the same line, to the left, as one drives on the right.
pub(crate) const BACK: f32 = 150.0;
const BACK_ASIDE: f32 = 1.5;
/// So many places on from where the route leans it may go back.
const BACK_SOON: i32 = 4;
/// Looked at this far from it each way.
const BACK_FAR: [f32; 3] = [20.0, 30.0, 40.0];
/// How wide a turn back is drawn at least and at most, and how long the ways to it and from it are.
const BACK_WIDE: (f32, f32) = (9.0, 16.0);
const BACK_LONG: f32 = 60.0;
/// Two corners this near each other are one move: both get their arrows at once.
const CLOSE: f32 = 45.0;
/// As long as the direction changes by this much the bend goes on.
const BEND_LEAST: f32 = 15.0;
/// Two corners right after each other, to one side and to the other, add up to nothing: each is one of
/// its own where it turns at least this many degrees up to where the road turns the other way, which is
/// where it does so by this many within [`STEP`] metres.
const TURN_ALONE: f32 = 60.0;
const OTHER_WAY: f32 = 12.0;
/// A corner to the other side turns this many degrees there. Within so many metres it leaves a bend only
/// the room up to it ([`Bend::room`]), and that is never taken for less than so many.
const OTHER_TURN: f32 = 35.0;
const ROOM: (f32, f32) = (4.0, 28.0);
/// Nothing turns the other way near a bend.
pub(crate) const OPEN: (f32, f32) = (f32::INFINITY, f32::INFINITY);
/// How many arrows stand round a corner, and how far apart: at least, and at most in a long bend.
const SIGNS: usize = 9;
const SIGN_STEP: f32 = 2.8;
const SIGN_STEP_LONG: f32 = 5.0;
/// How far outside the route's line they stand in a bend: where it begins, and where it ends.
const SIGN_IN: f32 = 4.0;
const SIGN_OUT: f32 = 6.5;
/// An arrow beside the lane would be seen from its edge: it is turned to the player so far that it
/// never stands more than this many degrees off from facing them.
const SIGN_FACES: f32 = 55.0;
/// A street corner's arrows start at the edge of the road the player comes in on, where the crossing
/// road begins, sweep across to its far edge and go on along it: at most this many sweep in, this many
/// go on, and the first ones are turned this many degrees to the player in the lane.
const SIGNS_IN: usize = 8;
const SIGNS_ON: usize = 6;
const SIGN_TURNED: f32 = 35.0;
/// How far the edges are from the route's line when the game can't tell (the road the player comes in
/// on, the crossing one), and the least and the most they are taken to be.
const EDGE_IN: f32 = 6.0;
const EDGE_FAR: f32 = 6.5;
const EDGE_LEAST: f32 = 3.5;
const EDGE_MOST: f32 = 12.0;
/// Two arrows look like one heap to the player unless they stand this far apart to the side (against
/// how tall they are: how broad and how thick they look, and a little air), or the farther one is
/// this many times as far off. Looked at from the route, this far before the turn.
const SIGN_WIDE: f32 = 0.55;
const SIGN_THICK: f32 = 0.2;
const SIGN_DEEPER: f32 = 1.3;
pub const SIGN_EYE: f32 = 35.0;
/// An arrow shows only to a player it points the right way for: never from behind, where it points the
/// other way, nor from its edge (the cosine off its front), and none this near to their eyes, metres.
/// One that is hidden has to be seen this much better to come back, so nothing blinks.
const SEEN_FRONT: f32 = 0.2;
const SEEN_NEAR: f32 = 8.0;
const SEEN_AGAIN: (f32, f32) = (0.15, 3.0);
/// A corner is a street corner when the route passes this near to where its two straight ways meet.
const CORNER_TIGHT: f32 = 9.0;
/// A player who faces this much another way than the route leads, and across it (at least this
/// many degrees) between these many metres ahead of them, gets arrows where they meet it. It is
/// looked for this far on along the route.
const LEAD_OFF: f32 = 50.0;
const LEAD_ACROSS: f32 = 40.0;
const LEAD_NEAR: f32 = 8.0;
const LEAD_FAR: f32 = 40.0;
const LEAD_ON: f32 = 70.0;

/// Whether a place is on a road, as the game knows it; `None` when it can't tell.
pub type OnRoad<'a> = &'a dyn Fn(Vec3) -> Option<bool>;

/// A route to the goal.
pub struct Route {
    points: Vec<Vec3>,
    /// The metres from each point to the goal.
    left: Vec<f32>,
}

/// The next turn on a route.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    /// Degrees, left positive: 45 (bear), 90, 135 (sharp) or 180 (back) either way.
    pub degrees: i32,
    /// Where it starts (metres left to the goal), as the game's own directions count it.
    pub left: f32,
}

/// One of the big arrows at a corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sign {
    /// On the route's height.
    pub at: Vec3,
    /// Which way it faces away from the player, radians (the game's heading): seen along it the
    /// arrow points right (the corner's `degrees` below 0) or left.
    pub heading: f32,
}

impl Sign {
    /// Whether a player whose eyes are at `eye` is to see it; `now`: whether it shows already.
    pub fn seen(&self, eye: Vec3, now: bool) -> bool {
        let to = Vec3::new(self.at.x - eye.x, self.at.y - eye.y, 0.0);
        let away = to.length().max(0.1);
        let face = look_direction(Rotation { pitch: 0.0, roll: 0.0, yaw: self.heading });
        let front = (to.x * face.x + to.y * face.y) / away;
        let (more, farther) = if now { (0.0, 0.0) } else { SEEN_AGAIN };
        front > SEEN_FRONT + more && away > SEEN_NEAR + farther
    }
}

/// The arrows of a row, `size` metres tall, that stand apart for a player at `eye`: along the same
/// line, the first one first, none hidden behind the one before it.
pub fn spread(signs: &[Sign], eye: Vec3, size: f32) -> Vec<Sign> {
    /// Between two arrows the row is looked at in so many places.
    const FINE: usize = 4;
    // Which way it is, how far off, and how broad it looks, radians.
    let looks = |s: &Sign| {
        let to = Vec3::new(s.at.x - eye.x, s.at.y - eye.y, 0.0);
        let away = to.length().max(1.0);
        let face = look_direction(Rotation { pitch: 0.0, roll: 0.0, yaw: s.heading });
        let (front, edge) = ((to.x * face.x + to.y * face.y) / away, (to.x * face.y - to.y * face.x) / away);
        (heading_of(to), away, (SIGN_WIDE * front.abs() + SIGN_THICK * edge.abs()) * size / away)
    };
    let mut kept: Vec<Sign> = Vec::new();
    for i in 0..signs.len() * FINE {
        let (a, part) = (signs[i / FINE], (i % FINE) as f32 / FINE as f32);
        let b = match signs.get(i / FINE + 1) {
            Some(b) => *b,
            None if part > 0.0 => break,
            None => a,
        };
        let s = Sign { at: a.at + (b.at - a.at) * part, heading: wrap_angle(a.heading + wrap_angle(b.heading - a.heading) * part) };
        if let Some(last) = kept.last() {
            let (l, m) = (looks(last), looks(&s));
            let apart = wrap_angle(m.0 - l.0).abs() >= (l.2 + m.2) / 2.0;
            let deeper = m.1 >= l.1 * SIGN_DEEPER || l.1 >= m.1 * SIGN_DEEPER;
            // Never nearer each other than they were, so there are not more of them than before.
            if last.at.distance(s.at) < a.at.distance(b.at).max(SIGN_STEP) - 0.1 || !(apart || deeper) {
                continue;
            }
        }
        kept.push(s);
    }
    kept
}

/// The big arrows that stand at a corner, as in the game's own races: a row that follows the turn
/// along its outer side, from beside the lane the player comes in to across the junction.
#[derive(Clone, Debug, PartialEq)]
pub struct Corner {
    /// Where its middle is (metres left to the goal), and on the ground.
    pub left: f32,
    pub at: Vec3,
    /// The player is past it with fewer metres left than this.
    pub until: f32,
    /// Degrees, left positive.
    pub degrees: f32,
    /// The arrows, the first one the route comes by first.
    pub signs: Vec<Sign>,
    /// How far the road's edges are from the route's line, where the game told them: the road the
    /// player comes in on, the crossing road's far edge and its near one.
    pub road: Option<[f32; 3]>,
    pub(crate) bend: Bend,
}

impl Corner {
    /// It as a turn the directions show.
    pub fn turn(&self) -> Turn {
        self.bend.turn()
    }

    /// Counted from the goal of a route that is this much longer from there on.
    pub(crate) fn shift(&mut self, by: f32) {
        let b = &mut self.bend;
        for l in [&mut self.left, &mut self.until, &mut b.start, &mut b.end, &mut b.counted, &mut b.middle] {
            *l += by;
        }
    }

    /// The middle of the arrows.
    pub fn center(&self) -> Vec3 {
        self.signs.iter().fold(Vec3::ZERO, |sum, s| sum + s.at) * (1.0 / self.signs.len().max(1) as f32)
    }
}

/// A bend that is a turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bend {
    pub(crate) start: f32,
    pub(crate) end: f32,
    /// Degrees in all, left positive.
    pub(crate) total: f32,
    /// Where the game counts to, and where it turns the most.
    pub(crate) counted: f32,
    pub(crate) middle: f32,
    /// How far from its middle the road begins to turn the other way, before it and after it, metres.
    pub(crate) room: (f32, f32),
}

impl Bend {
    fn turn(&self) -> Turn {
        let degrees = match self.total.abs() {
            s if s < 65.0 => 45,
            s if s < 115.0 => 90,
            s if s < 150.0 => 135,
            _ => 180,
        };
        Turn { degrees: if self.total < 0.0 { -degrees } else { degrees }, left: self.counted }
    }

    /// The place to look on from for the bend after this one, which was found looking from `from`:
    /// always farther on than that. (A bend measured without the opposite one right before it may
    /// end where the look began, and would be found again from there for ever.)
    pub(crate) fn past(&self, from: f32) -> f32 {
        self.end.min(self.middle - STEP).min(from - 1.0)
    }
}

pub(crate) fn flat(v: Vec3) -> Vec3 {
    let long = Vec3::new(v.x, v.y, 0.0).length().max(1e-6);
    Vec3::new(v.x / long, v.y / long, 0.0)
}

impl Route {
    /// The route through `points`; `None` for fewer than two.
    pub fn new(points: Vec<Vec3>) -> Option<Route> {
        if points.len() < 2 {
            return None;
        }
        // Summed from the goal, so a place's number doesn't move as points fall off at the start.
        let mut left = alloc::vec![0.0; points.len()];
        for i in (0..points.len() - 1).rev() {
            left[i] = left[i + 1] + points[i].distance(points[i + 1]);
        }
        (left[0] > 1.0).then_some(Route { points, left })
    }

    /// Its points between the places `from` and `to` (metres left), as the game gave them (for the log).
    pub fn points(&self, from: f32, to: f32) -> impl Iterator<Item = Vec3> + '_ {
        self.points.iter().zip(&self.left).filter(move |(_, l)| (to..=from).contains(*l)).map(|(p, _)| *p)
    }

    /// How long it is, metres.
    pub fn length(&self) -> f32 {
        self.left[0]
    }

    /// Where on the route `me` is: the metres left from its closest place, and how far off it `me`
    /// is. `near`: the point the game says the player is at (looked at round it only, so a road
    /// the route crosses or comes back on isn't taken for it).
    pub fn place(&self, me: Vec3, near: Option<usize>) -> (f32, f32) {
        let last = self.points.len() - 1;
        let round = |from: usize, to: usize| {
            let mut best = (self.left[from], f32::INFINITY);
            for i in from..to {
                let (a, b) = (self.points[i], self.points[i + 1]);
                let ab = b - a;
                let len2 = ab.dot(ab);
                let t = if len2 > 0.0 { ((me - a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
                let d = me.distance(a + ab * t);
                if d < best.1 {
                    best = (self.left[i] + (self.left[i + 1] - self.left[i]) * t, d);
                }
            }
            best
        };
        if let Some(n) = near {
            let found = round(n.min(last).saturating_sub(3), (n + 12).min(last));
            if found.1 < 40.0 {
                return found;
            }
        }
        round(0, last)
    }

    /// The place `left` metres before the goal.
    pub fn at(&self, left: f32) -> Vec3 {
        let left = left.clamp(0.0, self.left[0]);
        // The metres left go down along the points: the first point at or after the place.
        let i = self.left.partition_point(|&l| l > left);
        if i == 0 {
            return self.points[0];
        }
        let (a, b) = (i - 1, i.min(self.points.len() - 1));
        let span = self.left[a] - self.left[b];
        let t = if span > 0.0 { (self.left[a] - left) / span } else { 0.0 };
        self.points[a] + (self.points[b] - self.points[a]) * t
    }

    /// From the place `from` to the place `to` (both metres left), if they are apart on the map.
    pub(crate) fn way(&self, from: f32, to: f32) -> Option<Vec3> {
        let d = self.at(to) - self.at(from);
        (d.x * d.x + d.y * d.y > 1.0).then_some(d)
    }

    /// How much the route turns at `left`, degrees (left positive), over `reach` metres each way.
    pub(crate) fn bend(&self, left: f32, reach: f32) -> f32 {
        match (self.way(left + reach, left), self.way(left, left - reach)) {
            (Some(a), Some(b)) => wrap_angle(heading_of(b) - heading_of(a)).to_degrees(),
            _ => 0.0,
        }
    }

    /// How much the route turns in all from the place `from` to the place `to`, degrees (left
    /// positive).
    pub(crate) fn turned(&self, from: f32, to: f32) -> f32 {
        const FINE: f32 = 2.5;
        let mut last: Option<f32> = None;
        let mut sum = 0.0;
        // The direction of each short piece against the one before, summed up.
        for k in 0..(((from - to) / FINE) as i32).max(1) {
            let l = from - k as f32 * FINE;
            let Some(way) = self.way(l, l - FINE) else { continue };
            let h = heading_of(way);
            if let Some(before) = last {
                sum += wrap_angle(h - before).to_degrees();
            }
            last = Some(h);
        }
        sum
    }

    /// Where the bend between the places `from` and `to` starts, the way the game counts to it
    /// (the point before the one where it turns the most, if that is near, else that one itself),
    /// and where it turns the most.
    fn bend_start(&self, from: f32, to: f32, left_turn: bool) -> (f32, f32) {
        let mut most = (0.0, from, (from + to) / 2.0);
        for i in 1..self.points.len() - 1 {
            if self.left[i] > from || self.left[i] < to {
                continue;
            }
            let (a, b) = (self.points[i] - self.points[i - 1], self.points[i + 1] - self.points[i]);
            if a.x * a.x + a.y * a.y < 0.01 || b.x * b.x + b.y * b.y < 0.01 {
                continue;
            }
            let turn = wrap_angle(heading_of(b) - heading_of(a));
            // Right back it may count as either way round.
            let turn = if turn.to_degrees().abs() > BACK { turn.abs() } else if left_turn { turn } else { -turn };
            if turn > most.0 + 0.01 {
                let near = self.left[i - 1] - self.left[i] <= CORNER;
                most = (turn, self.left[if near { i - 1 } else { i }], self.left[i]);
            }
        }
        (most.1, most.2)
    }

    /// The place between these two where the route turns the most, whichever way round.
    fn goes_back(&self, start: f32, end: f32) -> f32 {
        let mut most = (0.0, (start + end) / 2.0);
        let mut l = start;
        while l >= end {
            let turn = self.bend(l, STEP).abs();
            if turn > most.0 {
                most = (turn, l);
            }
            l -= 1.0;
        }
        most.1
    }

    /// How far to the left of its way there the route comes back between these places, metres, where it
    /// goes the way `a` first.
    fn aside(&self, start: f32, end: f32, a: Vec3) -> f32 {
        let aside = |from: f32, to: f32, a: Vec3| {
            let off = self.at(to) - self.at(from);
            a.x * off.y - a.y * off.x
        };
        let mut side_by = aside(start, end, flat(a));
        // Farther out from where it goes back the two ways are told apart better, as long as they still
        // run side by side.
        let middle = self.goes_back(start, end);
        for far in BACK_FAR {
            let (from, to) = (middle + far, middle - far);
            if from > self.length() || to < 5.0 {
                break;
            }
            let Some((a, b)) = self.way(from, from - 5.0).zip(self.way(to, to - 5.0)) else { break };
            let (a, b) = (flat(a), flat(b));
            if a.x * b.x + a.y * b.y > -0.75 {
                break;
            }
            side_by = aside(from, to, a);
        }
        side_by
    }

    /// `total` degrees between these places, the right way round for a turn back.
    fn way_back(&self, start: f32, end: f32, total: f32) -> f32 {
        let start = start.min(self.length());
        // Straight back the pieces before and after it may have been summed up either way.
        let Some((a, b)) = self.way(start, start - 5.0).zip(self.way(end + 5.0, end)) else { return total };
        let turn = wrap_angle(heading_of(b) - heading_of(a)).to_degrees();
        if total.abs() <= BACK && (turn.abs() <= BACK || total.abs() > 90.0) {
            return total;
        }
        let side_by = self.aside(start, end, a);
        let side = if side_by < -BACK_ASIDE { -1.0 } else { 1.0 };
        total.abs().max(turn.abs()).min(180.0) * side
    }

    /// From the place `from` as far as the route doesn't turn `least` degrees to the other side than `side`,
    /// at most `by` metres: back along it, or on where `by` is negative.
    fn own(&self, from: f32, by: f32, side: f32, least: f32) -> f32 {
        let on = |k: i32| from + k as f32 * by.signum();
        (1..=by.abs() as i32).map(on).take_while(|&l| self.bend(l, STEP) * side.signum() > -least).last().unwrap_or(from)
    }

    /// The first bend after the place `from` that is a turn, within `ahead` metres.
    pub(crate) fn next_bend(&self, from: f32, ahead: f32) -> Option<Bend> {
        // Looked at on a grid counted from the goal, so the turn stands still as the player nears.
        let first = (from / STEP) as i32;
        let last = ((from - ahead).max(STEP) / STEP) as i32;
        let bend = |i: i32| self.bend(i as f32 * STEP, CHORD);
        let mut i = first;
        while i >= last {
            let mut here = bend(i);
            if here.abs() >= BEND_SEEN {
                // It only leans here, and right after that it goes back: that is the turn.
                if here.abs() <= BACK {
                    if let Some(k) = (1..=BACK_SOON).map(|d| i - d).find(|&k| k >= last && bend(k).abs() > BACK) {
                        (i, here) = (k, bend(k));
                    }
                }
                // The whole bend: as long as the road keeps turning the same way round it.
                // (Right back it may count as either way round.)
                let same = |k: i32| bend(k) * here.signum() >= BEND_LEAST || bend(k).abs() > BACK;
                let (mut before, mut after) = (i, i);
                while before < i + 4 && same(before + 1) {
                    before += 1;
                }
                while after > i - 10 && after > 1 && same(after - 1) {
                    after -= 1;
                }
                let (mut start, mut end) = (before as f32 * STEP + CHORD, after as f32 * STEP - CHORD);
                let mut total = self.way_back(start, end, self.turned(start, end));
                if here.abs() <= BACK && total.abs() <= BACK && (total.abs() < TURN_LEAST || total * here < 0.0) {
                    let (s, e) = (self.own(start - CHORD, CHORD, here, OTHER_WAY), self.own(end + CHORD, -CHORD, here, OTHER_WAY));
                    let alone = self.turned(s, e);
                    if alone * here.signum() >= TURN_ALONE {
                        (start, end, total) = (s, e, alone);
                    }
                }
                if total.abs() < TURN_LEAST {
                    // The road only leans here: on to what comes after it.
                    i = after - 1;
                    continue;
                }
                let (counted, middle) = self.bend_start(start, end, total > 0.0);
                let free = |by: f32| {
                    let long = (self.own(middle, by, total, OTHER_TURN) - middle).abs();
                    if long < ROOM.1 - 0.5 { long.max(ROOM.0) } else { f32::INFINITY }
                };
                let room = if total.abs() > BACK { OPEN } else { (free(ROOM.1), free(-ROOM.1)) };
                return Some(Bend { start, end, total, counted, middle, room });
            }
            i -= 1;
        }
        None
    }

    /// The first turn after the place `from`, within [`TURN_AHEAD`].
    pub fn next_turn(&self, from: f32) -> Option<Turn> {
        let t = self.next_bend(from, TURN_AHEAD)?.turn();
        Some(Turn { left: t.left.min(from), ..t })
    }

    /// The corners that get their arrows with the player at `from`: the next one within `ahead`
    /// metres, and the one after it when it follows so closely that both are one move.
    pub fn corners(&self, from: f32, ahead: f32) -> Vec<Corner> {
        let mut found = Vec::new();
        let mut at = from;
        while found.len() < 2 {
            let Some(b) = self.next_bend(at, ahead) else { break };
            // The last metres onto the goal itself are no corner.
            if b.middle < 15.0 || from - b.middle > ahead {
                break;
            }
            if found.last().is_some_and(|f: &Corner| f.left - b.middle > CLOSE) {
                break;
            }
            found.extend(self.corner(&b, &|_| None));
            at = b.past(at);
        }
        found
    }

    /// The corner with its arrows put where the road's edges are, as `on_road` tells them.
    pub fn placed(&self, c: &Corner, on_road: OnRoad<'_>) -> Corner {
        self.corner(&c.bend, on_road).unwrap_or_else(|| c.clone())
    }

    pub(crate) fn corner(&self, b: &Bend, on_road: OnRoad<'_>) -> Option<Corner> {
        let (mut signs, road) = match self.street_corner(b, on_road) {
            Some(found) => found,
            None => (self.round(b)?, None),
        };
        // Where it turns the other way right after this none is to stand in the way there.
        if b.room.1.is_finite() {
            let turns = b.middle - b.room.1 - 2.0;
            signs.retain(|s| (0..=17).map(|i| self.at(turns - i as f32 * 2.0) - s.at).all(|d| d.x * d.x + d.y * d.y > 16.0));
        }
        if signs.len() < 3 {
            return None;
        }
        Some(Corner { left: b.middle, at: self.at(b.middle), until: (b.middle - PAST).min(b.end + CHORD), degrees: b.total, signs, road, bend: *b })
    }

    /// The way into a bend, before it begins.
    fn way_in(&self, b: &Bend) -> Option<Vec3> {
        let (top, start) = (self.length(), b.start.min(self.length()));
        if b.room.0.is_finite() {
            return self.way(b.middle + b.room.0, b.middle + b.room.0 * 0.4);
        }
        self.way((start + 10.0).min(top), start).or_else(|| self.way(start, start - 4.0)).or_else(|| self.way(start, start - 8.0))
    }

    /// A street corner's arrows: from the edge of the road the player comes in on, where the crossing
    /// road begins, in a sweep across to its far edge, and on along that. With them the edges as the
    /// game told them (in, far, near), if it did. `None` for a bend that is no street corner.
    fn street_corner(&self, b: &Bend, on_road: OnRoad<'_>) -> Option<(Vec<Sign>, Option<[f32; 3]>)> {
        let d_in = flat(self.way_in(b)?);
        let d_out = if b.room.1.is_finite() {
            self.way(b.middle - b.room.1 * 0.4, b.middle - b.room.1)
        } else {
            self.way(b.end, b.end - 10.0).or_else(|| self.way(b.end + 8.0, b.end))
        };
        let d_out = flat(d_out?);
        let into = heading_of(d_in);
        let angle = wrap_angle(heading_of(d_out) - into).to_degrees();
        if angle * b.total <= 0.0 || !(35.0..=150.0).contains(&angle.abs()) {
            return None;
        }
        let cross = |a: Vec3, c: Vec3| a.x * c.y - a.y * c.x;
        let turn = cross(d_in, d_out);
        // Where the two straight ways meet, and the route must pass near it.
        let (a0, b0) = (self.at(b.start.min(b.middle + b.room.0).min(self.length())), self.at(b.end.max(b.middle - b.room.1)));
        let (s, u) = (cross(b0 - a0, d_out) / turn, cross(b0 - a0, d_in) / turn);
        if !(0.0..=60.0).contains(&s) || !(-60.0..=0.0).contains(&u) {
            return None;
        }
        let mut p = a0 + d_in * s;
        let mut near = (f32::INFINITY, p.z);
        let mut l = b.start.min(self.length());
        while l >= b.end.max(0.0) {
            let q = self.at(l);
            let off = Vec3::new(q.x - p.x, q.y - p.y, 0.0).length();
            if off < near.0 {
                near = (off, q.z);
            }
            l -= 1.0;
        }
        if near.0 > CORNER_TIGHT {
            return None;
        }
        p.z = near.1;
        // Which side the route turns to: 1 right, -1 left. The outside of the turn is the other one.
        let side = if b.total < 0.0 { 1.0 } else { -1.0 };
        let outside = |d: Vec3| Vec3::new(-d.y, d.x, 0.0) * side;
        let (n_in, n_out) = (outside(d_in), outside(d_out));
        // How far the road goes out from the route's line: the last metre that is road.
        let wide = |from: Vec3, n: Vec3| -> Option<f32> {
            let mut last = None;
            for k in 1..=14 {
                match on_road(from + n * k as f32)? {
                    true => last = Some(k as f32),
                    false if last.is_some() || k > 3 => break,
                    false => {}
                }
            }
            last.filter(|&w| w < 14.0).map(|w| (w + 0.5).clamp(EDGE_LEAST, EDGE_MOST))
        };
        // Looked at twice, away from the crossing itself: the narrower one is the road.
        let both = |a: Option<f32>, c: Option<f32>| match (a, c) {
            (Some(a), Some(c)) => Some(a.min(c)),
            (a, c) => a.or(c),
        };
        let edge = |along: Vec3, n: Vec3| both(wide(p + along * 18.0, n), wide(p + along * 27.0, n));
        let found = [edge(d_in * -1.0, n_in), edge(d_out, n_out), edge(d_out, n_out * -1.0)];
        let w_in = found[0].unwrap_or(EDGE_IN);
        let w_far = found[1].unwrap_or(EDGE_FAR);
        let w_near = found[2].or(found[1]).unwrap_or(EDGE_FAR);
        let road = found.iter().any(|f| f.is_some()).then_some([w_in, w_far, w_near]);
        // The edge the player comes in along, the crossing road's far edge and its near one.
        let (pe, po, pn) = (p + n_in * w_in, p + n_out * w_far, p + n_out * -w_near);
        let begin = (cross(pn - pe, d_out) / turn).clamp(-16.0, -4.0);
        let far = (cross(po - pe, d_out) / turn).clamp(0.0, 16.0);
        let (s0, c0, t0) = (pe + d_in * begin, pe + d_in * far, po);
        // The sweep, with the metres along it.
        let mut line: Vec<(Vec3, f32)> = Vec::new();
        for i in 0..=48 {
            let t = i as f32 / 48.0;
            let at = s0 * ((1.0 - t) * (1.0 - t)) + c0 * (2.0 * t * (1.0 - t)) + t0 * (t * t);
            let long = line.last().map_or(0.0, |q| q.1 + at.distance(q.0));
            line.push((at, long));
        }
        let whole = line[48].1;
        let count = ((whole / SIGN_STEP + 0.5) as usize).clamp(3, SIGNS_IN);
        let step = whole / count as f32;
        // Along the far edge the arrows stand in its line; before it they are turned to the lane.
        let end_off = (90.0 - angle.abs()).clamp(-SIGN_FACES, SIGN_FACES);
        let facing = |off: f32| wrap_angle(into + side * off.clamp(-60.0, 60.0).to_radians());
        let mut signs = Vec::new();
        for i in 0..count {
            let want = i as f32 * step;
            let k = line.iter().position(|q| q.1 >= want).unwrap_or(48).max(1);
            let (a, z) = (line[k - 1], line[k]);
            let t = if z.1 > a.1 { (want - a.1) / (z.1 - a.1) } else { 0.0 };
            let done = (wrap_angle(heading_of(z.0 - a.0) - into).to_degrees().abs() / angle.abs()).clamp(0.0, 1.0);
            signs.push(Sign { at: a.0 + (z.0 - a.0) * t, heading: facing(end_off + (1.0 - done) * SIGN_TURNED) });
        }
        // Not across the way the route goes on where it turns the other way right after it.
        let on = if b.room.1.is_finite() { ((b.room.1 / SIGN_STEP) as usize).clamp(1, SIGNS_ON) } else { SIGNS_ON };
        for i in 0..on {
            signs.push(Sign { at: t0 + d_out * (i as f32 * SIGN_STEP), heading: facing(end_off) });
        }
        Some((signs, road))
    }

    /// The arrows where the route turns back at one place, often on the very line it came: round as a car
    /// would go, from the road it comes on over to the one back.
    fn round_back(&self, b: &Bend) -> Option<Vec<Sign>> {
        let start = b.start.min(self.length());
        let at = self.goes_back(start, b.end);
        let p = self.at(at);
        // The road's own way there, and not how the route leans at the end of it.
        let from = (at + BACK_FAR[1]).min(self.length());
        let d = flat(self.way(from, at + 12.0).filter(|_| from > at + 17.0).or_else(|| self.way_in(b))?);
        let wide = self.aside(start, b.end, d).abs().clamp(BACK_WIDE.0, BACK_WIDE.1);
        let over = Vec3::new(-d.y, d.x, 0.0) * (wide * b.total.signum());
        let far = d * -BACK_LONG;
        let (a, z) = (self.at((at + BACK_LONG).min(self.length())).z - p.z, self.at((at - BACK_LONG).max(0.0)).z - p.z);
        let u = Route::new(alloc::vec![p + far + Vec3::new(0.0, 0.0, a), p, p + over, p + over + far + Vec3::new(0.0, 0.0, z)])?;
        let turn = u.next_bend(u.length(), BACK_LONG * 2.0)?;
        u.round(&turn)
    }

    /// A bend's arrows: along the route's line, moved to the outside of the turn.
    fn round(&self, b: &Bend) -> Option<Vec<Sign>> {
        if b.total.abs() > BACK && self.bend(self.goes_back(b.start.min(self.length()), b.end), STEP).abs() > BACK {
            return self.round_back(b);
        }
        let into = heading_of(self.way_in(b)?);
        // Which side the route turns to: 1 right, -1 left.
        let side = if b.total < 0.0 { 1.0 } else { -1.0 };
        // The line the arrows stand on: the route's, moved to the outside of the turn, with the metres
        // along it and how far the turn has got there, degrees.
        let mut line: Vec<(Vec3, f32, f32)> = Vec::new();
        let (mut got, mut last) = (0.0f32, into);
        let mut l = (b.start + 12.0).min(b.middle + b.room.0);
        let last_place = (b.end - 30.0).max(b.middle - b.room.1);
        while l >= last_place {
            // Looked at over some metres, so a sharp corner becomes a curve.
            let Some(way) = self.way(l + 6.0, l - 6.0) else {
                l -= 1.0;
                continue;
            };
            let h = heading_of(way);
            let by = -wrap_angle(h - last).to_degrees() * side;
            // Straight back it may count as either way round: it is the way the whole turn goes.
            got += if by < -BACK { by + 360.0 } else { by };
            last = h;
            let part = (got / b.total.abs()).clamp(0.0, 1.0);
            let d = flat(way);
            let at = self.at(l) + Vec3::new(-d.y, d.x, 0.0) * (side * (SIGN_IN + (SIGN_OUT - SIGN_IN) * part));
            // Where the line runs back on itself (the inner side of a kink) it is not moved along.
            let long = line.last().map_or(0.0, |p| p.1 + Vec3::new(at.x - p.0.x, at.y - p.0.y, 0.0).length());
            line.push((at, long, got));
            l -= 1.0;
        }
        let whole = line.last()?.1;
        // From where the turn can be seen to have begun to where it is nearly done: the arrows fill it,
        // from a little before. A short turn goes on along the road out, a long one gets its middle.
        let after = |part: f32| line.iter().find(|p| p.2 >= b.total.abs() * part).map(|p| p.1);
        let first = after(0.1)?;
        let long = after(0.9).unwrap_or(whole) - first;
        let count = (SIGNS - 1) as f32;
        let step = (long / count).clamp(SIGN_STEP, SIGN_STEP_LONG);
        let start = if long > step * count { first + (long - step * count) / 2.0 } else { first - 2.0 }.max(0.0);
        let mut signs = Vec::new();
        for i in 0..SIGNS {
            let want = start + i as f32 * step;
            let Some(k) = line.iter().position(|p| p.1 >= want) else { break };
            let (at, long, got) = line[k];
            let before = line[k.saturating_sub(1)];
            let t = if long > before.1 { (want - before.1) / (long - before.1) } else { 1.0 };
            let got = before.2 + (got - before.2) * t;
            // Square to the turn's outside, but never so far round that it is seen from its edge.
            let off = (90.0 - got).clamp(-SIGN_FACES, SIGN_FACES).to_radians();
            signs.push(Sign { at: before.0 + (at - before.0) * t, heading: wrap_angle(into + side * off) });
        }
        Some(signs)
    }

    /// Arrows for a player at `me` who faces (`facing`, the heading) across the route some way ahead
    /// of them, as on a street that crosses it: where they meet it, turning onto it. Also how many
    /// metres are left there. `None` when they face along it, or it isn't in front of them.
    pub fn lead(&self, left: f32, me: Vec3, facing: f32, on_road: OnRoad<'_>) -> Option<(Corner, f32)> {
        let off = |way: Vec3| wrap_angle(heading_of(way) - facing).to_degrees().abs();
        // On their way along it, if only in a bend.
        if off(self.way(left, left - 8.0)?) < LEAD_OFF {
            return None;
        }
        let ahead = look_direction(Rotation { pitch: 0.0, roll: 0.0, yaw: facing });
        let cross = |a: Vec3, c: Vec3| a.x * c.y - a.y * c.x;
        let mut l = left;
        let (met, on) = loop {
            if l < 12.0 || l < left - LEAD_ON {
                return None;
            }
            let a = self.at(l);
            let (piece, to) = (self.at(l - 2.0) - a, a - me);
            let turn = cross(ahead, piece);
            if turn.abs() > 1e-3 {
                let (s, t) = (cross(to, piece) / turn, cross(to, ahead) / turn);
                if (0.0..=1.0).contains(&t) && (LEAD_NEAR..=LEAD_FAR).contains(&s) {
                    if !(LEAD_ACROSS..=180.0 - LEAD_ACROSS).contains(&off(piece)) {
                        return None;
                    }
                    break (a + piece * t, l - 2.0 * t);
                }
            }
            l -= 2.0;
        };
        // The way they come, and the route from where they meet it.
        let mut points = alloc::vec![Vec3::new(me.x - ahead.x * 40.0, me.y - ahead.y * 40.0, met.z), met];
        let mut l = on - 3.0;
        while l > (on - 60.0).max(0.0) {
            points.push(self.at(l));
            l -= 3.0;
        }
        let path = Route::new(points)?;
        let b = path.next_bend(path.length() - 20.0, 70.0)?;
        Some((path.corner(&b, on_road)?, on))
    }
}

/// How far ahead a corner's arrows come up at `speed` (m/s): near it at low speed, much earlier at
/// high speed (the way it takes to brake grows with the square of it).
pub fn reach(speed: f32) -> f32 {
    let v = speed.clamp(0.0, 90.0);
    (30.0 + 3.0 * v + 0.05 * v * v).min(500.0)
}

/// The speed the reach goes by: up at once, down gently over `seconds`, so nothing jumps when the
/// player brakes hard.
pub fn eased(before: f32, speed: f32, seconds: f32) -> f32 {
    if speed >= before { speed } else { speed + (before - speed) * (1.0 - seconds.clamp(0.0, 3.0) / 3.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[(f32, f32)]) -> Route {
        Route::new(points.iter().map(|&(x, y)| Vec3::new(x, y, 10.0)).collect()).unwrap()
    }

    #[test]
    fn places_are_told_by_the_metres_left() {
        let r = line(&[(0.0, 0.0), (0.0, 100.0), (50.0, 100.0)]);
        assert_eq!(r.length(), 150.0);
        assert_eq!(r.at(150.0), Vec3::new(0.0, 0.0, 10.0));
        assert_eq!(r.at(50.0), Vec3::new(0.0, 100.0, 10.0));
        assert!(r.at(20.0).distance(Vec3::new(30.0, 100.0, 10.0)) < 0.01);
        assert_eq!(r.at(-5.0), Vec3::new(50.0, 100.0, 10.0));
        assert_eq!(r.place(Vec3::new(3.0, 40.0, 10.0), None), (110.0, 3.0));
        assert!(Route::new(alloc::vec![Vec3::ZERO]).is_none());
    }

    #[test]
    fn the_games_point_settles_a_road_driven_twice() {
        // North, round a block, and over the first road again.
        let r = line(&[(0.0, 0.0), (0.0, 100.0), (100.0, 100.0), (100.0, 50.0), (-100.0, 50.0)]);
        let me = Vec3::new(0.0, 50.0, 10.0);
        assert_eq!(r.place(me, Some(0)).0, 400.0);
        // A point that is nowhere near: the whole route is looked through.
        assert!(r.place(Vec3::new(-99.0, 50.0, 10.0), Some(0)).0 < 2.0);
    }

    #[test]
    fn the_next_turn_is_found_and_stands_still() {
        // A right turn after 200 m, then a left one.
        let r = line(&[(0.0, 0.0), (0.0, 200.0), (150.0, 200.0), (150.0, 400.0)]);
        for gone in [0.0, 33.0, 120.0, 180.0] {
            let from = r.length() - gone;
            assert_eq!(r.next_turn(from), Some(Turn { degrees: -90, left: 350.0 }), "after {gone} m");
        }
        assert_eq!(r.next_turn(r.length() - 260.0), Some(Turn { degrees: 90, left: 200.0 }));
        assert_eq!(r.next_turn(150.0), None, "straight to the goal");
    }

    #[test]
    fn turns_are_told_apart() {
        let kind = |to: (f32, f32)| line(&[(0.0, 0.0), (0.0, 200.0), to]).next_turn(250.0).map(|t| t.degrees);
        assert_eq!(kind((100.0, 300.0)), Some(-45));
        assert_eq!(kind((-100.0, 300.0)), Some(45));
        assert_eq!(kind((-100.0, 200.0)), Some(90));
        assert_eq!(kind((100.0, 110.0)), Some(-135));
        assert_eq!(kind((20.0, 300.0)), None, "the road only leans");
        // Back on the other side of the road.
        let back = line(&[(0.0, 0.0), (0.0, 200.0), (-10.0, 200.0), (-10.0, 0.0)]);
        assert_eq!(back.next_turn(390.0).map(|t| t.degrees), Some(180));
    }

    #[test]
    fn a_street_corner_is_one_whole_turn() {
        // The game's own route round a corner in Vice City: "Turn Right, 10 m" on its map.
        let r = line(&[
            (-392.888, 1740.686), (-388.880, 1747.699), (-383.589, 1757.112), (-375.344, 1764.457), (-364.627, 1763.734), (-358.853, 1760.229),
            (-280.0, 1712.0),
        ]);
        let (left, _) = r.place(Vec3::new(-391.39, 1748.69, 10.0), Some(0));
        let t = r.next_turn(left).unwrap();
        assert_eq!(t.degrees, -90);
        assert!((8.0..15.0).contains(&(left - t.left)), "{} m", left - t.left);
        // In the corner: still the same turn, now.
        let t = r.next_turn(t.left - 8.0).unwrap();
        assert_eq!(t.degrees, -90);
    }

    #[test]
    fn the_games_own_turns_are_found() {
        // The same drive farther on: "Turn Left, 39 m", and then a bend of 50 degrees, "Turn Right".
        let r = line(&[
            (-333.8, 1745.5), (-326.3, 1741.2), (-319.4, 1737.3), (-314.8, 1734.7), (-309.2, 1731.5), (-303.6, 1728.3), (-298.8, 1725.7), (-291.6, 1721.6),
            (-276.5, 1715.8), (-263.0, 1723.0), (-257.7, 1732.2), (-253.6, 1739.3), (-249.4, 1746.5), (-245.2, 1753.8), (-241.0, 1761.0), (-236.8, 1768.3),
            (-230.9, 1777.2), (-222.6, 1788.9), (-210.7, 1804.1), (-204.4, 1812.9), (-198.7, 1822.7), (-194.3, 1830.3), (-190.3, 1837.8), (-180.0, 1852.9),
            (-163.8, 1860.6), (-158.1, 1861.7), (-150.0, 1863.3), (-143.4, 1864.7), (-135.9, 1866.2), (-126.5, 1868.2), (-118.7, 1869.7), (-109.1, 1872.2),
        ]);
        let (left, _) = r.place(Vec3::new(-326.53, 1741.83, 10.0), None);
        let t = r.next_turn(left).unwrap();
        assert_eq!(t.degrees, 90);
        assert!((left - t.left - 39.0).abs() < 3.0, "{} m", left - t.left);
        let (left, _) = r.place(Vec3::new(-241.3, 1761.3, 10.0), None);
        let t = r.next_turn(left).unwrap();
        assert_eq!(t.degrees, -45);
        assert!((85.0..100.0).contains(&(left - t.left)), "{} m", left - t.left);
        // Past it there is only the road to the goal.
        assert_eq!(r.next_turn(45.0), None);
    }

    #[test]
    fn a_long_bend_is_no_turn() {
        // A quarter of a circle of 120 m, as on a motorway.
        let pts: Vec<(f32, f32)> = (0..=45)
            .map(|i| {
                let a = (i as f32 * 2.0).to_radians();
                (120.0 * (1.0 - a.cos()), 120.0 * a.sin())
            })
            .collect();
        let r = line(&pts);
        assert_eq!(r.next_turn(r.length()), None);
    }

    /// Which way an arrow's tip points, degrees (the heading).
    fn tip(c: &Corner, s: &Sign) -> f32 {
        (s.heading + if c.degrees < 0.0 { -1.0 } else { 1.0 } * core::f32::consts::FRAC_PI_2).to_degrees()
    }

    #[test]
    fn a_street_corners_arrows_sweep_in_from_the_roads_edge() {
        // North on a road 14 m wide, then left on one 16 m wide.
        let r = line(&[(0.0, 0.0), (0.0, 200.0), (-150.0, 200.0)]);
        let road = |p: Vec3| Some((p.x.abs() <= 7.0 && p.y <= 208.0) || (p.y - 200.0).abs() <= 8.0);
        let plain = r.corners(300.0, 200.0).remove(0);
        let c = r.placed(&plain, &road);
        let (a, z) = (c.signs[0], *c.signs.last().unwrap());
        assert_eq!(c.road, Some([7.5, 8.5, 8.5]));
        assert!(c.degrees > 80.0 && (10..=14).contains(&c.signs.len()), "{c:?}");
        // From the near right corner of the crossing, at the road's edge and not in a lane ...
        assert!((a.at.x - 7.5).abs() < 0.3 && (a.at.y - 191.5).abs() < 0.3, "{a:?}");
        // ... across to the far edge, and on along it.
        assert!(z.at.x < -10.0 && (z.at.y - 208.5).abs() < 0.3, "{z:?}");
        assert!(c.signs.iter().all(|s| s.at.x <= 7.6 && s.at.y <= 208.6 && (s.at.x > -1.0 || s.at.y > 208.0)), "{c:?}");
        // Each one farther round than the one before, evenly spaced, and to the left in the end.
        for w in c.signs.windows(2) {
            assert!((2.0..3.6).contains(&w[0].at.distance(w[1].at)), "{w:?}");
            assert!(wrap_angle((tip(&c, &w[1]) - tip(&c, &w[0])).to_radians()) >= -0.01, "{w:?}");
        }
        assert!((45.0..65.0).contains(&tip(&c, &a)) && (tip(&c, &z) - 90.0).abs() < 1.0, "{} {}", tip(&c, &a), tip(&c, &z));
        // Right: the same the other way round.
        let r = line(&[(0.0, 0.0), (0.0, 200.0), (150.0, 200.0)]);
        let m = r.placed(&r.corners(300.0, 200.0)[0], &road);
        assert_eq!(c.signs.len(), m.signs.len());
        for (s, t) in c.signs.iter().zip(&m.signs) {
            assert!((s.at.x + t.at.x).abs() < 0.1 && (s.at.y - t.at.y).abs() < 0.1 && (s.heading + t.heading).abs() < 0.02);
        }
        // When the game can't tell where the edges are: a road of the usual width.
        assert_eq!(plain.road, None);
        assert!((plain.signs[0].at.x - 6.0).abs() < 0.3 && (plain.signs[0].at.y - 193.5).abs() < 0.3, "{plain:?}");
        // A narrow street, and a road so wide that it has no edge within reach.
        let lane = |p: Vec3| Some(p.x.abs() <= 3.0 || (p.y - 200.0).abs() <= 3.0);
        assert_eq!(r.placed(&m, &lane).road, Some([3.5, 3.5, 3.5]));
        assert_eq!(r.placed(&m, &|_| Some(true)).road, None);
    }

    /// How far apart two arrows look from `eye`, against how tall the farther one looks, and how many
    /// times as far off the farther one is.
    fn apart(eye: Vec3, a: &Sign, b: &Sign) -> (f32, f32) {
        let (a, b) = (a.at - eye, b.at - eye);
        let (x, y) = (a.length().min(b.length()), a.length().max(b.length()));
        (wrap_angle(heading_of(a) - heading_of(b)).abs() * y, y / x)
    }

    #[test]
    fn the_arrows_stand_apart_for_a_player_on_the_way_in() {
        // As at -1328, -1839 and -1073, -2033 (2026-12-19): a wide road, where the first seven arrows
        // stood one behind the other.
        for (wide, side) in [(5.0, 1.0), (9.0, 1.0), (12.0, 1.0), (9.0, -1.0)] {
            let r = line(&[(0.0, 0.0), (0.0, 200.0), (150.0 * side, 200.0)]);
            let road = |p: Vec3| Some((p.x.abs() <= wide && p.y <= 200.0 + wide) || (p.y - 200.0).abs() <= wide);
            let c = r.placed(&r.corners(300.0, 200.0)[0], &road);
            let eye = r.at(c.left + SIGN_EYE);
            let heap = c.signs.windows(2).filter(|w| apart(eye, &w[0], &w[1]).0 < 1.0).count();
            let s = spread(&c.signs, eye, 2.5);
            // On a wider road they stand farther to the side, and hide each other less.
            assert!((heap >= 2 || wide > 5.0) && (5..=c.signs.len()).contains(&s.len()), "{wide} m: {heap} {} {s:?}", c.signs.len());
            assert_eq!(s[0], c.signs[0], "it still starts at the road's edge");
            assert!(s.last().unwrap().at.distance(c.signs.last().unwrap().at) < 3.0);
            for w in s.windows(2) {
                let (to_the_side, deeper) = apart(eye, &w[0], &w[1]);
                assert!((to_the_side > 1.2 || deeper >= SIGN_DEEPER) && w[0].at.distance(w[1].at) > 2.6, "{wide} m: {to_the_side} {deeper}");
            }
        }
        // Straight ahead of the player: a few, one far behind the other.
        let row: Vec<Sign> = (0..9).map(|i| Sign { at: Vec3::new(3.0, 35.0 + i as f32 * 3.6, 10.0), heading: -0.6 }).collect();
        let s = spread(&row, Vec3::new(0.0, 0.0, 10.0), 2.5);
        assert_eq!(s.len(), 3, "{s:?}");
        assert!(spread(&[], Vec3::ZERO, 2.5).is_empty() && spread(&row[..1], Vec3::ZERO, 2.5).len() == 1);
    }

    #[test]
    fn an_arrow_is_never_seen_from_behind_nor_right_beside_the_player() {
        // Right at a crossing; the arrows face the player who comes from the south.
        let r = line(&[(0.0, 0.0), (0.0, 200.0), (150.0, 200.0)]);
        let c = &r.corners(300.0, 200.0)[0];
        let from = |x: f32, y: f32| c.signs.iter().filter(|s| s.seen(Vec3::new(x, y, 11.5), false)).count();
        for y in [60.0, 120.0, 165.0] {
            assert_eq!(from(0.0, y), c.signs.len(), "on the way in, at {y}");
        }
        // Through it and on its way out the whole row is gone; beyond it they would point back to the left.
        assert!(r.place(Vec3::new(12.0, 200.0, 10.0), None).0 < c.until, "{c:?}");
        assert_eq!(from(30.0, 225.0), 0);
        // From the other roads: from behind, and the first ones from the side.
        assert_eq!(from(0.0, 260.0), 0);
        assert_eq!(from(-60.0, 200.0), 0);
        for s in &c.signs {
            let right = wrap_angle(s.heading - core::f32::consts::FRAC_PI_2);
            let points = look_direction(Rotation { pitch: 0.0, roll: 0.0, yaw: right });
            for (x, y) in [(0.0, 100.0), (-20.0, 190.0), (6.0, 185.0), (14.0, 200.0), (40.0, 190.0), (-30.0, 230.0)] {
                let eye = Vec3::new(x, y, 11.5);
                let to = s.at - eye;
                if s.seen(eye, true) {
                    // Its tip is on the right, as they see it.
                    assert!(to.x * points.y - to.y * points.x < 0.0 && to.length() > SEEN_NEAR, "{eye:?} {s:?}");
                }
            }
            // It doesn't blink: what shows stays a little longer than it takes to come up.
            let close = s.at - look_direction(Rotation { pitch: 0.0, roll: 0.0, yaw: s.heading }) * (SEEN_NEAR + 1.5);
            assert!(s.seen(close, true) && !s.seen(close, false));
        }
    }

    #[test]
    fn a_slanting_corner_and_one_at_the_routes_start_get_their_arrows() {
        // South, then 73 degrees left, as in the user's picture.
        let (s, c) = (73f32.to_radians().sin(), 73f32.to_radians().cos());
        let r = line(&[(0.0, 200.0), (0.0, 0.0), (150.0 * s, -150.0 * c)]);
        let k = &r.corners(r.length(), 300.0)[0];
        assert!((60.0..85.0).contains(&k.degrees) && k.signs.len() >= 10, "{k:?}");
        // They begin on the player's right (west, going south), before the crossing.
        assert!(k.signs[0].at.x < -5.0 && k.signs[0].at.y > 3.0, "{k:?}");
        assert!(k.signs.iter().all(|s| s.at.x.is_finite() && s.at.y.is_finite() && s.heading.is_finite()));
        for w in k.signs.windows(2) {
            assert!((1.8..3.8).contains(&w[0].at.distance(w[1].at)), "{w:?}");
        }
        // The route begins 6 m before its first corner.
        let r = line(&[(0.0, 194.0), (0.0, 200.0), (-150.0, 200.0)]);
        let k = &r.corners(r.length(), 300.0)[0];
        assert!(k.degrees > 70.0 && k.signs[0].at.x > 4.0 && k.signs.last().unwrap().at.x < -8.0, "{k:?}");
    }

    #[test]
    fn the_arrows_go_round_a_turn_back_and_a_long_bend() {
        let r = line(&[(0.0, 0.0), (0.0, 200.0), (-12.0, 200.0), (-12.0, 0.0)]);
        let c = &r.corners(350.0, 200.0)[0];
        assert!(c.degrees > 150.0 && c.signs.len() == SIGNS, "{c:?}");
        assert!(c.signs[0].at.x > 3.0 && c.signs[SIGNS - 1].at.x < -12.0, "{c:?}");
        assert!(c.signs.iter().any(|s| s.at.y > 205.0), "{c:?}");
        // A wide bend to the right: along its outer edge, none on the road.
        let bend: Vec<(f32, f32)> = (0..=9).map(|i| (i as f32 * 10.0).to_radians()).map(|a| (30.0 - 30.0 * a.cos(), 200.0 + 30.0 * a.sin())).collect();
        let mut all = alloc::vec![(0.0, 0.0)];
        all.extend(bend);
        all.push((230.0, 230.0));
        let r = line(&all);
        let c = &r.corners(r.length() - 120.0, 200.0)[0];
        for s in &c.signs {
            let from = Vec3::new(s.at.x - 30.0, s.at.y - 200.0, 0.0).length();
            assert!((33.0..38.0).contains(&from), "{from} {s:?}");
        }
    }

    #[test]
    fn a_player_facing_across_the_route_is_led_onto_it() {
        // The route goes west along y = 10; the player comes at it from the south, facing north.
        let r = line(&[(100.0, 10.0), (-200.0, 10.0)]);
        let me = Vec3::new(0.0, -15.0, 10.0);
        let left = r.place(me, None).0;
        let (c, on) = r.lead(left, me, 0.0, &|_| None).unwrap();
        assert!(c.degrees > 60.0 && (on - 200.0).abs() < 3.0, "{on} {c:?}");
        // From their right, across the road, and on along its far edge the way it goes.
        assert!(c.signs[0].at.x > 4.0 && c.signs.iter().all(|s| s.at.y > -15.0), "{c:?}");
        let z = c.signs.last().unwrap();
        assert!(z.at.x < -8.0 && (z.at.y - 16.5).abs() < 0.5, "{c:?}");
        // Facing away from it, along it, or with it too far off: none.
        assert!(r.lead(left, me, core::f32::consts::PI, &|_| None).is_none());
        assert!(r.lead(left, Vec3::new(0.0, 10.0, 10.0), core::f32::consts::FRAC_PI_2, &|_| None).is_none());
        assert!(r.lead(left, Vec3::new(0.0, -80.0, 10.0), 0.0, &|_| None).is_none());
        // On the route's own road, facing back along it: none, even with the route's start behind them.
        let r = line(&[(0.0, 0.0), (0.0, -300.0)]);
        assert!(r.lead(280.0, Vec3::new(2.0, -20.0, 10.0), 0.0, &|_| None).is_none());
        assert!(r.lead(280.0, Vec3::new(2.0, -20.0, 10.0), 1.0, &|_| None).is_none());
    }

    #[test]
    fn a_corners_arrows_stand_still() {
        let r = line(&[(0.0, 0.0), (0.0, 200.0), (150.0, 200.0), (150.0, 400.0)]);
        let far = r.corners(450.0, 150.0);
        assert_eq!(far.len(), 1, "the next corner is too far behind this one");
        assert_eq!(r.corners(365.0, 150.0)[0], far[0]);
        assert!(r.corners(540.0, 150.0).is_empty(), "too far ahead");
        // Past the first: the second one.
        assert!((r.corners(330.0, 150.0)[0].left - 200.0).abs() < 1.0);
        // Two at once when they follow closely, and none at the goal.
        let r = line(&[(0.0, 0.0), (0.0, 200.0), (40.0, 200.0), (40.0, 400.0), (50.0, 400.0)]);
        let both = r.corners(r.length() - 100.0, 150.0);
        assert_eq!(both.len(), 2);
        assert!(both[0].degrees < 0.0 && both[1].degrees > 0.0);
        assert!(r.corners(60.0, 150.0).is_empty(), "onto the goal itself");
    }

    #[test]
    fn faster_is_farther() {
        let at = |kmh: f32| reach(kmh / 3.6);
        assert!(at(0.0) <= 30.0 && (45.0..55.0).contains(&at(20.0)) && (75.0..95.0).contains(&at(50.0)));
        assert!((145.0..175.0).contains(&at(100.0)) && (250.0..290.0).contains(&at(160.0)) && at(250.0) > 430.0);
        // Braking hard from 200 to 50 km/h: it glides down, and follows at once going up.
        let mut v = 55.6;
        for _ in 0..10 {
            let next = eased(v, 13.9, 0.1);
            assert!(next < v && v - next < 1.6);
            v = next;
        }
        assert!(v > 35.0);
        assert_eq!(eased(13.9, 40.0, 0.1), 40.0);
    }

    #[test]
    fn two_corners_right_after_each_other_are_two_turns() {
        // As at -1197, 2003 (2026-12-19, "Turn Left"): left across the other half of the road, and at once
        // right onto the road beside it. The two added up to nothing, and neither was told.
        for leg in 12..=40 {
            for (first, second) in [(90.0f32, 90.0f32), (70.0, 95.0), (80.0, 65.0), (65.0, 120.0)] {
                for side in [1.0, -1.0] {
                    let (a, b) = ((90.0 + first).to_radians(), (90.0 + first - second).to_radians());
                    let p = (leg as f32 * a.cos(), 200.0 + leg as f32 * a.sin());
                    let way = [(0.0, 0.0), (0.0, 200.0), p, (p.0 + 250.0 * b.cos(), p.1 + 250.0 * b.sin())].map(|p| (p.0 * side, p.1));
                    let r = line(&way);
                    let about = alloc::format!("{leg} m, {first} and {second}, {side}");
                    let one = r.next_bend(r.length() - 100.0, 400.0).expect(&about);
                    assert!(one.total * side > 40.0 && (r.length() - one.middle - 200.0).abs() < 3.0, "{about}: {one:?}");
                    let two = r.next_bend(one.end.min(one.middle - STEP), 300.0).expect(&about);
                    assert!(two.total * side < -40.0 && (one.middle - two.middle - leg as f32).abs() < 3.0, "{about}: {one:?} {two:?}");
                    assert!(r.next_bend(two.end.min(two.middle - STEP), 200.0).is_none(), "{about}: no more");
                    // The first one's arrows point its way and none is in the route's own way on.
                    let c = r.corner(&one, &|_| None).expect(&about);
                    assert!(c.signs.len() >= 4 && c.degrees * side > 0.0, "{about}: {c:?}");
                    if one.room.1.is_finite() {
                        for s in &c.signs {
                            let off = (0..60).map(|i| r.at(two.middle - i as f32 * 0.5)).map(|q| q.distance(s.at)).fold(f32::INFINITY, f32::min);
                            assert!(off > 3.0, "{about}: {off} {s:?}");
                        }
                    }
                    let eye = r.at(c.left + 40.0) + Vec3::new(0.0, 0.0, 1.5);
                    assert!(c.signs.iter().filter(|s| s.seen(eye, false)).count() >= 4, "{about}: {c:?}");
                    assert!(r.corner(&two, &|_| None).is_some_and(|c| c.signs.len() >= 3), "{about}");
                }
            }
        }
        // Into the lane beside it is still no turn.
        let lane = line(&[(0.0, 0.0), (0.0, 200.0), (3.5, 212.0), (3.5, 400.0)]);
        assert_eq!(lane.next_turn(lane.length()), None);
        // Nor is a bend of a road that winds a little.
        let winding = line(&[(0.0, 0.0), (0.0, 200.0), (9.0, 215.0), (9.0, 400.0)]);
        assert_eq!(winding.next_turn(winding.length()), None);
    }
}
