//! Which way to go next on a GPS route: the one turn the directions and the big arrows are about.
//! It is settled when it is first seen and stays until the player is past it, also when the game
//! finds the route again from where they are. Only where there is a way to choose: a corner another
//! road leads on from, and an exit, where the road goes on and the route leaves it at however small
//! an angle. A roundabout is one turn, the one out of it. No calls into the game: whether a place is
//! on a road is asked of the caller.

use alloc::vec::Vec;

use zrox_rt::math::{heading_of, look_direction, wrap_angle, Rotation, Vec3};

use crate::route::{flat, Bend, BACK, Corner, OnRoad, Route, Sign, CHORD, OPEN, STEP, TURN_AHEAD};

/// A route found again still has the same turn when it passes this near to where that was, and to
/// where it led, [`OUT`] metres on.
const SAME: f32 = 12.0;
const OUT: f32 = 20.0;
/// The tail of a turn the player is past is no turn of its own, this near to it.
const TAIL: f32 = 30.0;
/// Two turns this near each other: the second one shows as soon as the player is through the first.
const CLOSE: f32 = 45.0;
/// A bend that turns less than this many degrees, this near to a roundabout, leads into it; one that
/// turns more only when it is right at it.
const INTO_RING: f32 = 75.0;
const INTO_TURN: f32 = 60.0;
const AT_RING: f32 = 30.0;
/// The same before a place where the route turns back, this near to it.
const INTO_BACK: f32 = 30.0;
/// A lane of its own for a turn begins no farther from that than this: the turn is what is told.
const LANE: f32 = 80.0;
/// Another road leads on from a corner when it is there at all of these distances, in a direction
/// this many degrees off from both the route's own ways.
const WAYS: [f32; 3] = [24.0, 14.0, 30.0];
const WAYS_OFF: f32 = 40.0;
/// Some roads the game doesn't know as such, as ramps under a motorway. The route is on one, and not
/// on a driveway, where it has been on a road before and comes out on one again: at least so many
/// places in a row, this far apart, looked for this far each way.
const LINK_BEFORE: u32 = 3;
const LINK_AFTER: u32 = 6;
const LINK_STEP: f32 = 10.0;
const LINK_FAR: f32 = 300.0;
/// A turn the player comes to from another side than it was looked at from (degrees) is another turn:
/// told by the way to it from this far before it on, or from the route's start when that is at least
/// so near.
const CAME_OFF: f32 = 50.0;
const CAME_FROM: (f32, f32) = (20.0, 10.0);
/// A roundabout's least and greatest radius, metres.
const RING: (f32, f32) = (7.0, 60.0);
/// Most of the route in it goes round it (the cosine off that way).
const RING_ROUND: f32 = 0.7;
/// And it nowhere turns this many degrees at one place: a sharp corner also has a circle through three of
/// its places.
const RING_CORNER: f32 = 65.0;
/// Exits are looked for this far ahead, at places this far apart, so many at a time.
const FORKS_AHEAD: f32 = 500.0;
const FORK_STEP: f32 = 10.0;
const FORKS_AT_ONCE: usize = 6;
/// So many bends are looked at for other roads at a time.
const LOOKS_AT_ONCE: u32 = 3;
/// The road that goes on is followed for this long, in pieces of this length, bending this much more
/// or less than it did before (degrees a metre).
const FORK_LONG: f32 = 120.0;
const FORK_PIECE: f32 = 5.0;
const FORK_BENDS: [f32; 7] = [0.0, 0.1, -0.1, 0.2, -0.2, 0.35, -0.35];
/// It is another road when there is ground between the two of at least this width, and still is this
/// many pieces on.
const FORK_GAP: f32 = 2.0;
const FORK_SURE: usize = 4;
/// The route leaves the road when it comes this far from where that would have gone on.
const FORK_OFF: f32 = 6.0;
/// The arrows at an exit: how many, how far apart, and how many degrees they are turned from facing
/// the player to the way out.
const FORK_SIGNS: usize = 9;
const FORK_SIGN_STEP: f32 = 3.6;
const FORK_TURNED: f32 = 35.0;
/// How much farther out or in an arrow may stand than the one before it, metres.
const FORK_SWAY: f32 = 0.6;
/// The road beside the route after it parted may be only the other way's half of the same road. It is
/// looked at from this far after that to this far, this far apart, up to so far to the side.
const HALF_FROM: f32 = 20.0;
const HALF_TO: f32 = 140.0;
const HALF_STEP: f32 = 10.0;
const HALF_WIDE: f32 = 30.0;
/// The traffic there goes the route's way, or comes against it, within so many degrees.
const HALF_SAME: f32 = 60.0;
/// Where the game doesn't tell that: an exit gets this much farther away from the road, and goes on
/// doing so over the last half of the way, metres.
const HALF_LEAVES: (f32, f32) = (8.0, 2.5);
/// The other half is beside the route from the first, no farther off than this where its traffic comes
/// against the route's, and than this where the game doesn't tell. When it wasn't and the route has
/// turned so many degrees away from the road it was on, as round a corner in a lane of its own, what is
/// beside it there belongs to the road it has come to.
const HALF_BEGINS: (f32, f32) = (18.0, 14.0);
const HALF_TURNED: f32 = 35.0;
/// (And so many are no more than the road's own bend.)
const HALF_STRAIGHT: f32 = 15.0;
/// A place is the same one as before this near to it.
const HALF_NEAR: f32 = 30.0;
/// A route that goes back the way it came, its two ways within this many degrees, always has a turn
/// there: a road alone never does that.
const BACK_OFF: f32 = 40.0;

/// What ways there are at a bend.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ways {
    /// Another road leads on from it, or the game can't tell.
    Choice,
    /// None but the route's.
    One,
    /// The route is on no road there, as on a driveway.
    NoRoad,
    /// It follows a roundabout with this middle and radius.
    Ring(Vec3, f32),
}

/// The next turn.
#[derive(Clone, Debug)]
pub struct Next {
    /// Another one than before has another number.
    pub id: u32,
    pub corner: Corner,
    /// The route is on no road there: no place for big arrows.
    pub off_road: bool,
    /// Where the route is a little past it, and how far off it was when it was looked at.
    out: Vec3,
    seen_at: f32,
    /// Which way the route comes to it, radians.
    came: Option<f32>,
}

/// Which way the traffic goes on the road nearest to a place: where that is, and its heading, radians.
pub type Traffic<'a> = &'a dyn Fn(Vec3) -> Option<(Vec3, f32)>;

/// What was found where a road leads on beside the route (for the log).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beside {
    pub at: Vec3,
    /// 1 left of the route, -1 right.
    pub side: f32,
    /// At how many places the traffic goes along the route and against it: on the route's own road,
    /// and on the one beside it.
    pub own: [u32; 2],
    pub other: [u32; 2],
    /// How far off that one is at first and at last, metres, and at how many places it was gone.
    pub away: [f32; 2],
    pub gone: u32,
    /// It is only the other half of the same road.
    pub half: bool,
}

/// What the player is being told about the route.
#[derive(Default)]
pub struct Guide {
    next: Option<Next>,
    count: u32,
    /// The turn the player last went through: where, and which way (1 left, -1 right).
    passed: Option<(Vec3, f32)>,
    /// What is known about the bends looked at: where, which way they turn, and how far off they
    /// were then.
    known: Vec<(Vec3, f32, Ways, f32)>,
    /// The exits found, the next one first, and how far they have been looked for: the metres left
    /// there, and where that is.
    forks: Vec<Corner>,
    looked: Option<(f32, Vec3)>,
    /// The places where a road beside the route was no exit, and what is new for the log.
    halves: Vec<(Vec3, f32)>,
    news: Vec<Beside>,
    /// How many more bends may be looked at this time.
    looks: u32,
}

impl Guide {
    /// Forgets the route.
    pub fn clear(&mut self) {
        let count = self.count;
        *self = Guide { count, ..Guide::default() };
    }

    /// The next turn on `r` with the player at `left`.
    pub fn next(&mut self, r: &Route, left: f32, on_road: OnRoad<'_>) -> Option<&Next> {
        self.next_with(r, left, on_road, &|_| None)
    }

    /// What was found beside the route since this was last asked.
    pub fn news(&mut self) -> Vec<Beside> {
        core::mem::take(&mut self.news)
    }

    /// As [`Guide::next`], with the game's word on which way the traffic goes.
    pub fn next_with(&mut self, r: &Route, left: f32, on_road: OnRoad<'_>, traffic: Traffic<'_>) -> Option<&Next> {
        let me = r.at(left);
        self.settle(r, left);
        if self.passed.is_some_and(|(at, _)| at.distance(me) > TAIL + 15.0) {
            self.passed = None;
        }
        self.looks = LOOKS_AT_ONCE;
        self.look_for_forks(r, left, on_road, traffic);
        // One that was on no road far off is looked at again nearer.
        if self.next.as_ref().is_some_and(|n| n.off_road && left - n.corner.left < n.seen_at * 0.6) {
            self.next = None;
        }
        let ahead: Vec<Corner> = self.forks.iter().filter(|f| left > f.left && !self.in_ring(f) && !self.is_tail(f.at, f.degrees)).cloned().collect();
        let fork = ahead.into_iter().find(|f| !self.is_lane(r, f, left, on_road));
        match (&self.next, &fork) {
            (Some(_), None) => return self.next.as_ref(),
            (Some(n), Some(f)) if f.left < n.corner.left + CLOSE => return self.next.as_ref(),
            _ => {}
        }
        // Not all of it looked at yet: what shows stays, and an exit farther on doesn't come up in the
        // turn's place.
        let Some(turn) = self.turn(r, left, on_road) else { return self.next.as_ref() };
        let (corner, off_road) = match (turn, fork) {
            (Some(t), Some(f)) if f.left > t.0.left + CLOSE => (f, false),
            (Some(t), _) => t,
            (None, Some(f)) => (f, false),
            (None, None) => {
                self.next = None;
                return None;
            }
        };
        // The same one as before keeps its number.
        let same = self.next.as_ref().filter(|n| n.corner.at.distance(corner.at) < 1.0).map(|n| n.id);
        let id = same.unwrap_or_else(|| {
            self.count += 1;
            self.count
        });
        self.next = Some(Next { id, out: r.at(corner.left - OUT), seen_at: left - corner.left, came: r.came(corner.left), corner, off_road });
        self.next.as_ref()
    }

    /// The turn as it was seen first, on the route as it is now; gone when the player is past it or
    /// the route no longer goes there.
    fn settle(&mut self, r: &Route, left: f32) {
        let Some(n) = &mut self.next else { return };
        let c = &mut n.corner;
        // In the turn itself the route is only what is left of it.
        if c.left < r.length() {
            let (there, off) = r.near(c.at, c.left, 60.0);
            if off > SAME {
                self.next = None;
                return;
            }
            c.shift(there - c.left);
        }
        if left <= c.until {
            self.passed = Some((c.at, c.degrees.signum()));
            self.next = None;
        } else if r.at(c.left - OUT).distance(n.out) > SAME {
            self.next = None;
        } else if let (Some(a), Some(b)) = (n.came, r.came(c.left)) {
            // The player has come round to it another way, and the arrows would be seen from behind.
            if wrap_angle(a - b).to_degrees().abs() > CAME_OFF {
                self.next = None;
            }
        }
    }

    fn is_tail(&self, at: Vec3, degrees: f32) -> bool {
        self.passed.is_some_and(|(p, side)| p.distance(at) < TAIL && side == degrees.signum())
    }

    /// Whether an exit leads on round a roundabout rather than out of it.
    fn in_ring(&self, f: &Corner) -> bool {
        self.known.iter().any(|&(_, side, ways, _)| matches!(ways, Ways::Ring(c, radius) if c.distance(f.at) < radius + 15.0 && side == f.degrees.signum()))
    }

    /// Whether an exit is only the lane for the turn right after it, to the same side: that turn has
    /// arrows of its own, and they would come up late after those at the lane. Not known this time
    /// counts as one, so nothing comes up that has to go again.
    fn is_lane(&mut self, r: &Route, f: &Corner, left: f32, on_road: OnRoad<'_>) -> bool {
        let Some(b) = r.next_bend(f.left - 5.0, LANE) else { return false };
        b.total.signum() == f.degrees.signum() && f.left - b.middle < LANE && matches!(self.ways(r, &b, left, on_road), None | Some(Ways::Choice))
    }

    /// What ways there are at `b`, as it was found out before or is now; `None`: not this time.
    fn ways(&mut self, r: &Route, b: &Bend, left: f32, on_road: OnRoad<'_>) -> Option<Ways> {
        let (at, side, off) = (r.at(b.middle), b.total.signum(), left - b.middle);
        if let Some(i) = self.known.iter().position(|k| k.0.distance(at) < 4.0 && k.1 == side) {
            if self.known[i].2 != Ways::NoRoad || off > self.known[i].3 * 0.6 {
                return Some(self.known[i].2);
            }
            self.known.remove(i);
        }
        self.looks = self.looks.checked_sub(1)?;
        let ways = match r.ring(b, on_road) {
            Some((c, radius)) => Ways::Ring(c, radius),
            None => r.ways(b, on_road),
        };
        if self.known.len() >= 48 {
            self.known.remove(0);
        }
        self.known.push((at, side, ways, off));
        Some(ways)
    }

    /// The first bend where there is a way to choose, and whether it is on no road; `None`: not known
    /// this time.
    fn turn(&mut self, r: &Route, left: f32, on_road: OnRoad<'_>) -> Option<Option<(Corner, bool)>> {
        let mut at = left;
        while let Some(b) = r.next_bend(at, TURN_AHEAD - (left - at)) {
            at = b.past(at);
            if self.is_tail(r.at(b.middle), b.total) {
                continue;
            }
            let ways = self.ways(r, &b, left, on_road)?;
            if let Ways::Ring(c, radius) = ways {
                // The one turn of a roundabout: the way out.
                match r.out_of(c, radius, &b) {
                    Some(out) if !self.is_tail(out.at, out.degrees) => return Some(Some((out, false))),
                    Some(out) => at = at.min(out.bend.end),
                    None => {}
                }
                continue;
            }
            if ways == Ways::One {
                continue;
            }
            let following = r.next_bend(at, INTO_RING);
            // The road only leans a little right before the place where the route turns back: that is the turn.
            if b.total.abs() < INTO_TURN && following.is_some_and(|n| n.total.abs() > BACK && b.middle - n.middle < INTO_BACK) {
                continue;
            }
            // Into a roundabout there is only one way.
            let (mut into_ring, mut then) = (false, following);
            for _ in 0..2 {
                let Some(n) = then else { break };
                if let Ways::Ring(c, radius) = self.ways(r, &n, left, on_road)? {
                    into_ring = b.total.abs() < INTO_TURN || c.distance(Vec3 { z: c.z, ..r.at(b.middle) }) < radius + AT_RING;
                    break;
                }
                // Right at it the route turns the other way first, onto it.
                then = r.next_bend(n.end.min(n.middle - 5.0), CLOSE).filter(|m| m.total * n.total < 0.0);
            }
            if into_ring {
                continue;
            }
            let Some(mut c) = r.corner(&b, &|_| None) else { continue };
            if following.is_some_and(|n| c.left - n.middle < CLOSE) {
                c.until = c.until.max(c.left - 5.0);
            }
            return Some(Some((c, ways == Ways::NoRoad)));
        }
        Some(None)
    }

    /// Looks for exits a little farther on, as far as they are looked for.
    fn look_for_forks(&mut self, r: &Route, left: f32, on_road: OnRoad<'_>, traffic: Traffic<'_>) {
        // Another route, or the player has turned back on it: from the start.
        if self.looked.is_some_and(|(l, at)| l > left || r.at(l).distance(at) > 5.0) {
            self.looked = None;
            self.forks.clear();
        }
        self.forks.retain(|f| left > f.until);
        let mut l = self.looked.map_or(left, |(l, _)| l - 0.1);
        for _ in 0..FORKS_AT_ONCE {
            // Counted from the goal, so the places are the same ones as the player nears.
            l = (l / FORK_STEP) as i32 as f32 * FORK_STEP;
            if l < FORK_STEP || l < left - FORKS_AHEAD {
                return;
            }
            let fork = r.fork(l, on_road).filter(|&(there, side)| !self.is_half(r, there, side, on_road, traffic));
            if let Some(f) = fork.and_then(|(there, side)| r.exit(there, side, on_road)) {
                l = l.min(f.left - 20.0);
                self.forks.push(f);
            }
            self.looked = Some((l, r.at(l)));
            l -= 0.1;
        }
    }

    /// Whether the road on the `side` of the route after the place `there` is only the other way's half
    /// of the same road, as round an island.
    fn is_half(&mut self, r: &Route, there: f32, side: f32, on_road: OnRoad<'_>, traffic: Traffic<'_>) -> bool {
        let at = r.at(there);
        if self.halves.iter().any(|h| h.1 == side && h.0.distance(at) < HALF_NEAR) {
            return true;
        }
        let found = r.beside(there, side, on_road, traffic);
        if self.news.len() < 8 {
            self.news.push(found);
        }
        if found.half {
            if self.halves.len() >= 24 {
                self.halves.remove(0);
            }
            self.halves.push((at, side));
        }
        found.half
    }
}

impl Route {
    /// Which way the route comes to the turn at `left`, where there is enough of it before that.
    fn came(&self, left: f32) -> Option<f32> {
        let from = (left + CAME_FROM.0).min(self.length());
        (from >= left + CAME_FROM.1).then(|| self.way(from, left + 3.0).map(heading_of)).flatten()
    }

    /// Whether the route is on a road at `left` that the game doesn't know as one.
    fn link(&self, left: f32, on_road: OnRoad<'_>) -> bool {
        let road = |step: f32, want: u32| {
            let mut row = 0;
            (3..=(LINK_FAR / LINK_STEP) as i32).map(|i| left + i as f32 * step).take_while(|l| (0.0..=self.length()).contains(l)).any(|l| {
                row = if on_road(self.at(l)) == Some(true) { row + 1 } else { 0 };
                row >= want
            })
        };
        road(LINK_STEP, LINK_BEFORE) && road(-LINK_STEP, LINK_AFTER)
    }

    /// The place nearest to `p`, within `window` metres of `left` along the route, and how far off
    /// it is on the map.
    fn near(&self, p: Vec3, left: f32, window: f32) -> (f32, f32) {
        let mut best = (left, f32::INFINITY);
        let mut l = (left + window).min(self.length());
        let last = (left - window).max(0.0);
        while l >= last {
            let q = self.at(l);
            let off = Vec3::new(q.x - p.x, q.y - p.y, 0.0).length();
            if off < best.1 {
                best = (l, off);
            }
            l -= 1.0;
        }
        best
    }

    /// The roundabout `b` follows, its middle and radius: a ring of road round a middle that isn't.
    fn ring(&self, b: &Bend, on_road: OnRoad<'_>) -> Option<(Vec3, f32)> {
        let (from, to) = ((b.start - CHORD).min(self.length()), b.end + CHORD);
        if from - to < 8.0 {
            return None;
        }
        // The circle through its beginning, middle and end.
        let (a, m, z) = (self.at(from), self.at((from + to) / 2.0), self.at(to));
        let (p, q) = (m - a, z - a);
        let (p2, q2) = (p.x * p.x + p.y * p.y, q.x * q.x + q.y * q.y);
        let d = 2.0 * (p.x * q.y - p.y * q.x);
        if d.abs() < 1.0 {
            return None;
        }
        let c = Vec3::new((q.y * p2 - p.y * q2) / d, (p.x * q2 - q.x * p2) / d, 0.0);
        let radius = c.length();
        let c = Vec3::new(a.x + c.x, a.y + c.y, m.z);
        if !(RING.0..=RING.1).contains(&radius) || on_road(c)? {
            return None;
        }
        // The route goes round it, all the way and always the same way round. (A turn back on one line also
        // has a circle through three of its places, and a wide crossing is road all round that.)
        let along = |l: f32| {
            let (d, out) = (flat(self.way(l + 2.0, l - 2.0)?), flat(self.at(l) - c));
            Some((out.x * d.y - out.y * d.x) * b.total.signum())
        };
        let steps = ((from - to) / 2.0) as i32;
        let (mut follows, mut back) = (0, false);
        for i in 0..=steps {
            let l = from - i as f32 * 2.0;
            let t = along(l).unwrap_or(-1.0);
            follows += i32::from(t > RING_ROUND);
            back |= t < 0.0 || self.bend(l, STEP).abs() > RING_CORNER;
        }
        if back || follows * 4 < (steps + 1) * 3 {
            return None;
        }
        let round = (0..16).filter(|&i| on_road(c + toward(i as f32 * 22.5) * radius) == Some(true)).count();
        (round >= 13).then_some((c, radius))
    }

    /// The turn out of the roundabout with this middle and radius, which `b` follows.
    fn out_of(&self, c: Vec3, radius: f32, b: &Bend) -> Option<Corner> {
        let off = |l: f32| {
            let p = self.at(l) - c;
            Vec3::new(p.x, p.y, 0.0).length() - radius
        };
        let gone = (0..200).map(|i| b.middle - i as f32).take_while(|&l| l > 20.0).find(|&l| off(l) > 4.0)?;
        // Back to where it left the ring.
        let middle = (0..20).map(|i| gone + i as f32).find(|&l| off(l) < 1.5).unwrap_or(gone);
        let p = self.at(middle) - c;
        // The way on from there against the way round the ring.
        let round = flat(Vec3::new(-p.y, p.x, 0.0)) * b.total.signum();
        let turn = wrap_angle(heading_of(self.way(middle - 6.0, middle - 18.0)?) - heading_of(round)).to_degrees();
        // Out is always to the other side than the ring goes, if only a little.
        let total = -b.total.signum() * (-turn * b.total.signum()).max(30.0);
        self.corner(&Bend { start: middle + 4.0, end: middle - 12.0, total, counted: middle + 4.0, middle, room: OPEN }, &|_| None)
    }

    /// Whether another road leads on from `b`.
    fn ways(&self, b: &Bend, on_road: OnRoad<'_>) -> Ways {
        let p = self.at(b.middle);
        let mut road = [false; 3];
        for (on, d) in road.iter_mut().zip([22.0, 0.0, -22.0]) {
            match on_road(self.at(b.middle + d)) {
                Some(is) => *on = is,
                None => return Ways::Choice,
            }
        }
        if road == [false; 3] {
            return if self.link(b.middle, on_road) { Ways::Choice } else { Ways::NoRoad };
        }
        // (No farther than where it turns the other way, right before or after it.)
        let (back, on) = (self.at(b.middle + b.room.0.min(28.0)) - p, self.at(b.middle - b.room.1.min(28.0)) - p);
        let (a, z) = (flat(back), flat(on));
        if b.total.abs() > 135.0 && a.x * z.x + a.y * z.y > toward(BACK_OFF).y {
            return Ways::Choice;
        }
        let own = |d: Vec3, way: Vec3| {
            let long = Vec3::new(way.x, way.y, 0.0).length();
            long > 1.0 && (d.x * way.x + d.y * way.y) / long > toward(WAYS_OFF).y
        };
        let other = (0..60).map(|i| toward(i as f32 * 6.0)).any(|d| !own(d, back) && !own(d, on) && WAYS.iter().all(|&m| on_road(p + d * m) == Some(true)));
        // The turn itself and the way to it or from it on a ramp the game doesn't know, though it ends on
        // a road: the game can't tell what other ways there are. (One place off the road is only a
        // route that cuts a corner.)
        let unknown = !road[1] && !(road[0] && road[2]);
        if other || (unknown && self.link(b.middle, on_road)) { Ways::Choice } else { Ways::One }
    }

    /// The ground between the road at `from` and the next one in the direction `n`: where it begins
    /// and how wide it is, looked at no farther than `most` metres.
    fn gap(&self, from: Vec3, n: Vec3, most: f32, on_road: OnRoad<'_>) -> Option<(f32, f32)> {
        let mut begins = None;
        let mut m = 1.0;
        while m <= most {
            match (begins, on_road(from + n * m)?) {
                (None, false) if m >= 2.0 => begins = Some(m),
                (Some(b), true) => return (m - b >= FORK_GAP).then_some((b, m - b)),
                _ => {}
            }
            m += 1.0;
        }
        begins.filter(|b| most - b >= FORK_GAP).map(|b| (b, most - b))
    }

    /// What leads on beside the route from where it is on its own, at `left`, on the `side` of it.
    fn beside(&self, left: f32, side: f32, on_road: OnRoad<'_>, traffic: Traffic<'_>) -> Beside {
        let mut found = Beside { at: self.at(left), side, ..Beside::default() };
        // Only as far as the route's next turn: what is beside it after that is another road.
        let bend = self.next_bend(left - 5.0, HALF_TO);
        let last = bend.map_or(4.0, |b| b.start.max(4.0));
        // It turns right there, away from the road that goes on: there is nothing beside it to look at,
        // and no half of a road does that.
        if let Some(b) = bend.filter(|b| left - HALF_FROM < b.start) {
            found.half = b.total.signum() == side;
            return found;
        }
        let mut away: Vec<f32> = Vec::new();
        // Whether what is beside it was so from the first, and whether the route has left it.
        let (mut at_once, mut left_it) = (None, false);
        for i in 0..=((HALF_TO - HALF_FROM) / HALF_STEP) as i32 {
            let l = left - HALF_FROM - i as f32 * HALF_STEP;
            if l < last {
                break;
            }
            let turned = -self.turned(left, l) * side;
            if i > 0 && at_once != Some(true) && turned > HALF_TURNED {
                left_it = true;
                break;
            }
            let Some(d) = self.way(l + 3.0, l - 3.0).map(flat) else { continue };
            let (p, n) = (self.at(l), Vec3::new(-d.y, d.x, 0.0) * side);
            let is_road = |m: i32| on_road(p + n * m as f32) == Some(true);
            let wide = HALF_WIDE as i32;
            // No ground beside it: both are one road there again.
            let Some(ground) = (2..=wide / 2).find(|&m| !is_road(m)) else {
                if turned < HALF_STRAIGHT {
                    at_once.get_or_insert(true);
                }
                continue;
            };
            let Some(road) = (ground + 1..=wide).find(|&m| is_road(m)) else {
                found.gone += 1;
                continue;
            };
            away.push(road as f32);
            let between = (ground + road) as f32 / 2.0;
            let before = found.other;
            let mut ask = |from: Vec3, own: bool| {
                let Some((node, heading)) = traffic(from) else { return };
                // The nearest one may be on the other road, or on a bridge.
                let (to, out) = (node - p, (node.x - p.x) * n.x + (node.y - p.y) * n.y);
                if (out < between) != own || out.abs() > HALF_WIDE + 10.0 || to.z.abs() > 5.0 {
                    return;
                }
                let off = wrap_angle(heading - heading_of(d)).to_degrees().abs();
                let count = if own { &mut found.own } else { &mut found.other };
                if off < HALF_SAME {
                    count[0] += 1;
                } else if off > 180.0 - HALF_SAME {
                    count[1] += 1;
                }
            };
            ask(p, true);
            ask(p + n * (road as f32 + 2.5), false);
            let near = match found.other {
                [_, against] if against > before[1] => HALF_BEGINS.0,
                [along, _] if along > before[0] => 0.0,
                _ if turned > HALF_STRAIGHT => 0.0,
                _ => HALF_BEGINS.1,
            };
            at_once.get_or_insert(road as f32 <= near);
        }
        if let (Some(a), Some(z)) = (away.first(), away.last()) {
            found.away = [*a, *z];
        }
        if left_it {
            return found;
        }
        // The game's word counts where it is right about the route's own road.
        let sure = |[a, b]: [u32; 2]| a >= 2 && a > 2 * b;
        let [along, against] = found.other;
        found.half = if sure(found.own) && sure([against, along]) {
            true
        } else if sure([along, against]) && found.own[1] <= found.own[0] {
            // (Nor is the other way's half where the game says nothing of the route's own road.)
            false
        } else {
            let leaves = away.last().is_some_and(|z| z - away[0] >= HALF_LEAVES.0 && z - away[away.len() / 2] >= HALF_LEAVES.1);
            found.gone < 2 && !leaves
        };
        found
    }

    /// The exit the route takes after the place `l`, if it does: the road goes on, much as it went
    /// before, and the route leaves it. Where the route is on its own, and which side of it the other
    /// road is on (1 left, -1 right).
    fn fork(&self, l: f32, on_road: OnRoad<'_>) -> Option<(f32, f32)> {
        if l + 25.0 > self.length() || l < FORK_STEP * 2.0 {
            return None;
        }
        // The way the road has here, how much it bends and how steep it is.
        let back = (self.length() - l).min(40.0);
        let bend = (self.turned(l + back, l) / back).clamp(-4.5, 4.5);
        let start = self.at(l);
        let heading = heading_of(self.way(l + 12.0, l)?) + (bend * 6.0).to_radians();
        let before = start - self.at(l + back);
        let steep = before.z / Vec3::new(before.x, before.y, 0.0).length().max(1.0);
        let on = |bend: f32, p: Vec3, long: f32| {
            let way = look_direction(Rotation { pitch: 0.0, roll: 0.0, yaw: heading + (bend * (long - FORK_PIECE / 2.0)).to_radians() });
            Vec3::new(p.x + way.x * FORK_PIECE, p.y + way.y * FORK_PIECE, start.z + steep * long)
        };
        let pieces = ((FORK_LONG.min(l) / FORK_PIECE) as usize).max(1);
        // Where the road would be if it went on as it did. On most roads the route is there too.
        let mut p = start;
        let leaves = (1..=pieces).any(|i| {
            p = on(bend, p, i as f32 * FORK_PIECE);
            i % 8 == 0 && self.near(p, l - i as f32 * FORK_PIECE, 25.0).1 >= FORK_OFF
        });
        if !leaves || !on_road(start)? {
            return None;
        }
        FORK_BENDS.iter().find_map(|more| {
            let (mut p, mut first, mut sure) = (start, None, 0);
            for i in 1..=pieces {
                let long = i as f32 * FORK_PIECE;
                p = on(bend + more, p, long);
                if !on_road(p)? {
                    return None;
                }
                let (there, off) = self.near(p, l - long, 25.0);
                let between = if off > 4.0 { self.gap(self.at(there), flat(p - self.at(there)), off, on_road) } else { None };
                match between {
                    Some(_) if sure == FORK_SURE => return first,
                    Some(_) => {
                        // Which side the other road is on: 1 left.
                        let (d, n) = (self.way(there + 2.0, there - 2.0)?, p - self.at(there));
                        first.get_or_insert((there, if d.x * n.y - d.y * n.x > 0.0 { 1.0 } else { -1.0 }));
                        sure += 1;
                    }
                    None => (first, sure) = (None, 0),
                }
            }
            None
        })
    }

    /// The arrows at an exit whose road is on its own from `left` on: on the ground between it and
    /// the road that goes on, which is on the `side` of it (1 left, -1 right).
    fn exit(&self, left: f32, side: f32, on_road: OnRoad<'_>) -> Option<Corner> {
        let into = heading_of(self.way(left + 10.0, left - 10.0)?);
        let mut off = 3.5;
        let mut signs = Vec::new();
        for i in 0..FORK_SIGNS {
            let l = left - i as f32 * FORK_SIGN_STEP;
            if l < 4.0 {
                break;
            }
            let d = flat(self.way(l + 2.0, l - 2.0)?);
            let n = Vec3::new(-d.y, d.x, 0.0) * side;
            if let Some((begins, wide)) = self.gap(self.at(l), n, 16.0, on_road) {
                // In one line, also where the ground between them is suddenly wider.
                let want = begins + (wide / 2.0).min(2.0) - 0.5;
                off = if signs.is_empty() { want } else { want.clamp(off - FORK_SWAY, off + FORK_SWAY) };
            }
            signs.push(Sign { at: self.at(l) + n * off, heading: wrap_angle(into + (side * FORK_TURNED).to_radians()) });
        }
        // The way out is on the other side.
        let total = -30.0 * side;
        let bend = Bend { start: left + 15.0, end: left - 40.0, total, counted: left + 20.0, middle: left, room: OPEN };
        (signs.len() >= 3).then(|| Corner { left, at: self.at(left), until: left - 30.0, degrees: total, signs, road: None, bend })
    }
}

/// The direction with this heading, degrees.
fn toward(degrees: f32) -> Vec3 {
    look_direction(Rotation { pitch: 0.0, roll: 0.0, yaw: degrees.to_radians() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[(f32, f32)]) -> Route {
        Route::new(points.iter().map(|&(x, y)| Vec3::new(x, y, 10.0)).collect()).unwrap()
    }

    /// Roads along these lines, each with its half width.
    fn roads(all: &[(&[(f32, f32)], f32)]) -> impl Fn(Vec3) -> Option<bool> {
        let all: Vec<(Vec<(f32, f32)>, f32)> = all.iter().map(|(l, w)| (l.to_vec(), *w)).collect();
        move |p| {
            Some(all.iter().any(|(l, w)| {
                l.windows(2).any(|s| {
                    let (a, b) = (s[0], s[1]);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let t = (((p.x - a.0) * dx + (p.y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                    (p.x - a.0 - dx * t).hypot(p.y - a.1 - dy * t) <= *w
                })
            }))
        }
    }

    /// Asked until everything within reach has been looked at.
    fn settled(g: &mut Guide, r: &Route, left: f32, on_road: OnRoad<'_>) -> Option<Next> {
        settled_with(g, r, left, on_road, &|_| None)
    }

    fn settled_with(g: &mut Guide, r: &Route, left: f32, on_road: OnRoad<'_>, traffic: Traffic<'_>) -> Option<Next> {
        for _ in 0..30 {
            g.next_with(r, left, on_road, traffic);
        }
        g.next_with(r, left, on_road, traffic).cloned()
    }

    /// The traffic on these lines, each driven from its first point to its last.
    fn lanes(all: &[&[(f32, f32)]]) -> impl Fn(Vec3) -> Option<(Vec3, f32)> {
        let all: Vec<Vec<(f32, f32)>> = all.iter().map(|l| l.to_vec()).collect();
        move |p| {
            let near = |s: &[(f32, f32)]| {
                let (a, b) = (Vec3::new(s[0].0, s[0].1, p.z), Vec3::new(s[1].0, s[1].1, p.z));
                let d = b - a;
                let at = a + d * ((p - a).dot(d) / d.dot(d)).clamp(0.0, 1.0);
                (at.distance(p), at, heading_of(d))
            };
            all.iter().flat_map(|l| l.windows(2).map(near).collect::<Vec<_>>()).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, at, h)| (at, h))
        }
    }

    fn circle(c: (f32, f32), radius: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
        let n = ((to - from).abs() / 22.5).round().max(1.0) as i32;
        (0..=n).map(|i| (from + (to - from) * i as f32 / n as f32).to_radians()).map(|a| (c.0 + radius * a.cos(), c.1 + radius * a.sin())).collect()
    }

    const MAIN: [(f32, f32); 2] = [(0.0, 0.0), (0.0, 1500.0)];

    #[test]
    fn a_motorway_exit_gets_arrows_between_the_roads() {
        // Off to the right at some 7 degrees, as no turn of 40 degrees ever is.
        let ramp = [(4.0, 400.0), (14.0, 480.0), (32.0, 560.0), (62.0, 640.0), (102.0, 710.0), (152.0, 770.0), (202.0, 830.0)];
        let mut way = alloc::vec![(0.0, 0.0), (0.0, 390.0)];
        way.extend(ramp);
        let on_road = roads(&[(&MAIN, 7.0), (&ramp, 3.0)]);
        for mirror in [1.0, -1.0] {
            let way: Vec<(f32, f32)> = way.iter().map(|p| (p.0 * mirror, p.1)).collect();
            let r = line(&way);
            let on_road = |p: Vec3| on_road(Vec3::new(p.x * mirror, p.y, p.z));
            let mut g = Guide::default();
            let n = settled(&mut g, &r, r.length() - 100.0, &on_road).expect("the exit");
            assert_eq!(n.corner.turn().degrees, if mirror > 0.0 { -45 } else { 45 }, "{n:?}");
            assert!(!n.off_road && (440.0..540.0).contains(&n.corner.at.y), "{:?}", n.corner.at);
            assert_eq!(n.corner.signs.len(), FORK_SIGNS);
            for s in &n.corner.signs {
                assert_eq!(on_road(s.at), Some(false), "on the ground between the roads: {s:?}");
                assert!(s.at.x * mirror > 7.0 && s.at.x * mirror < 60.0, "{s:?}");
                // Seen at a slant from the road, its tip to the side the exit is on.
                let tip = s.heading + if n.corner.degrees < 0.0 { -1.0 } else { 1.0 } * core::f32::consts::FRAC_PI_2;
                assert!(toward(tip.to_degrees()).x * mirror > 0.5, "{s:?}");
            }
            // The same one all the way there, and gone after it.
            for gone in [150.0, 300.0, 450.0, 480.0] {
                assert_eq!(g.next(&r, r.length() - gone, &on_road).map(|m| m.id), Some(n.id), "after {gone} m");
            }
            let left = n.corner.left - 35.0;
            assert!(settled(&mut g, &r, left, &on_road).is_none(), "{:?}", g.next);
        }
    }

    #[test]
    fn past_an_exit_there_is_nothing_to_tell() {
        let ramp = [(4.0, 400.0), (14.0, 480.0), (32.0, 560.0), (62.0, 640.0), (102.0, 710.0)];
        let on_road = roads(&[(&MAIN, 7.0), (&ramp, 3.0)]);
        assert!(settled(&mut Guide::default(), &line(&MAIN), 1400.0, &on_road).is_none());
    }

    #[test]
    fn a_road_that_bends_is_no_exit() {
        // A motorway in a long bend, the other way's road 24 m beside it, and one road of four lanes.
        let bend = |radius: f32| -> Vec<(f32, f32)> {
            let mut l = alloc::vec![(300.0 - radius, -300.0), (300.0 - radius, -100.0)];
            l.extend((0..=15).map(|i| (180.0 - i as f32 * 6.0).to_radians()).map(|a| (300.0 + radius * a.cos(), radius * a.sin())));
            l.push((600.0, radius));
            l
        };
        let (mine, theirs) = (bend(300.0), bend(324.0));
        assert!(settled(&mut Guide::default(), &line(&mine), 900.0, &roads(&[(&mine, 6.0), (&theirs, 6.0)])).is_none());
        assert!(settled(&mut Guide::default(), &line(&mine), 900.0, &roads(&[(&mine, 14.0)])).is_none());
    }

    #[test]
    fn a_corner_counts_only_where_there_is_a_way_to_choose() {
        let way = [(0.0, 0.0), (0.0, 200.0), (-200.0, 200.0)];
        let r = line(&way);
        let left = r.length() - 50.0;
        assert!(settled(&mut Guide::default(), &r, left, &roads(&[(&way, 5.0)])).is_none(), "only the road's own bend");
        for other in [[(0.0, 200.0), (0.0, 400.0)], [(0.0, 200.0), (200.0, 200.0)]] {
            let n = settled(&mut Guide::default(), &r, left, &roads(&[(&way, 5.0), (&other, 5.0)])).expect("a crossing");
            assert!(n.corner.turn().degrees == 90 && !n.off_road, "{n:?}");
            assert!((n.corner.left - 200.0).abs() < 3.0);
        }
        // The game can't tell, as when it has no such command: as if there were.
        assert!(settled(&mut Guide::default(), &r, left, &|_| None).is_some_and(|n| !n.off_road));
    }

    #[test]
    fn a_driveway_is_no_road() {
        // In from the street, then round the house.
        let way = [(0.0, 0.0), (0.0, 200.0), (-50.0, 200.0), (-50.0, 260.0), (-120.0, 260.0)];
        let r = line(&way);
        let on_road = roads(&[(&[(0.0, 0.0), (0.0, 400.0)], 6.0)]);
        let mut g = Guide::default();
        let n = settled(&mut g, &r, r.length() - 100.0, &on_road).unwrap();
        assert!(!n.off_road && (n.corner.at.y - 200.0).abs() < 3.0, "off the street: {n:?}");
        let n = settled(&mut g, &r, 150.0, &on_road).unwrap();
        assert!(n.off_road, "{n:?}");
    }

    #[test]
    fn a_roundabout_is_one_turn() {
        // From the south, round counterclockwise and out to the west: right, round to the left, right.
        let (c, radius) = ((0.0, 200.0), 20.0);
        let ring = circle(c, radius, 0.0, 360.0);
        let (south, west, north, east) =
            ([(0.0, 0.0), (0.0, 180.0)], [(-20.0, 200.0), (-250.0, 200.0)], [(0.0, 220.0), (0.0, 400.0)], [(20.0, 200.0), (200.0, 200.0)]);
        let on_road = roads(&[(&ring, 5.0), (&south, 5.0), (&west, 5.0), (&north, 5.0), (&east, 5.0)]);
        let mut way = south.to_vec();
        way.extend(circle(c, radius, -67.5, 180.0));
        way.push((-40.0, 200.0));
        way.push((-250.0, 200.0));
        let r = line(&way);
        let mut g = Guide::default();
        let n = settled(&mut g, &r, r.length() - 80.0, &on_road).expect("the way out");
        assert!(n.corner.at.distance(Vec3::new(-20.0, 200.0, 10.0)) < 14.0, "{:?} {:?} {:?}", n.corner, g.forks, g.known);
        assert!(n.corner.degrees < 0.0, "{n:?}");
        // The game finds the route again in the ring: still the same one.
        let mut from = circle(c, radius, 45.0, 180.0);
        from.push((-40.0, 200.0));
        from.push((-250.0, 200.0));
        let r = line(&from);
        assert_eq!(g.next(&r, r.length(), &on_road).map(|m| m.id), Some(n.id));
        // Out of it there is no more to tell.
        assert!(settled(&mut g, &r, 190.0, &on_road).is_none(), "{:?}", g.next);
    }

    #[test]
    fn a_lane_for_a_turn_is_no_exit() {
        // As at -1102, -1990 (2026-12-19): a lane of its own for the right turn at the next crossing.
        let lane = [(0.0, 325.0), (11.0, 345.0), (11.0, 400.0)];
        let on_road = roads(&[(&MAIN, 5.0), (&lane, 2.5), (&[(-300.0, 400.0), (300.0, 400.0)], 5.0)]);
        let r = line(&[(0.0, 0.0), (0.0, 325.0), (11.0, 345.0), (11.0, 400.0), (300.0, 400.0)]);
        // The traffic goes the same way on both.
        let traffic = lanes(&[&MAIN, &lane]);
        let mut g = Guide::default();
        let n = settled_with(&mut g, &r, r.length() - 150.0, &on_road, &traffic).expect("the turn");
        assert!(!g.forks.is_empty(), "the lane is seen");
        assert!(n.corner.turn().degrees == -90 && n.corner.at.distance(Vec3::new(11.0, 400.0, 10.0)) < 4.0, "{n:?}");
        // All the way there, from the first look on.
        let mut g = Guide::default();
        let mut left = r.length() - 100.0;
        while left > n.corner.left + 5.0 {
            if let Some(m) = g.next_with(&r, left, &on_road, &traffic) {
                assert!(m.corner.at.distance(n.corner.at) < 4.0, "{left:.0} m left: {m:?}");
            }
            left -= 2.5;
        }
        // The same lane with the crossing far off is an exit.
        let way = [(0.0, 0.0), (0.0, 325.0), (11.0, 345.0), (11.0, 600.0), (300.0, 600.0)];
        let on_road = roads(&[(&MAIN, 5.0), (&way[1..], 2.5), (&[(-300.0, 600.0), (300.0, 600.0)], 5.0)]);
        let r = line(&way);
        let traffic = lanes(&[&MAIN, &way[1..4]]);
        let n = settled_with(&mut Guide::default(), &r, r.length() - 150.0, &on_road, &traffic).expect("the exit");
        assert!(n.corner.turn().degrees == -45 && n.corner.at.y < 420.0, "{n:?}");
    }

    #[test]
    fn a_turn_on_a_ramp_the_game_doesnt_know_is_a_turn() {
        // As at -1490, -1668 (2026-12-19): down a ramp that parts in two lanes round an island, the left
        // one to a left turn under the motorway. The game knows neither as a road.
        let (before, street) = ([(0.0, 0.0), (0.0, 300.0)], [(-400.0, 440.0), (-30.0, 440.0)]);
        let right = [(0.0, 300.0), (0.0, 390.0), (12.0, 420.0), (30.0, 440.0)];
        let way = [(0.0, 0.0), (0.0, 390.0), (-4.0, 405.0), (-10.0, 425.0), (-22.0, 437.0), (-36.0, 440.0), (-400.0, 440.0)];
        let r = line(&way);
        let on_road = roads(&[(&before, 5.0), (&street, 6.0)]);
        let n = settled(&mut Guide::default(), &r, r.length() - 250.0, &on_road).expect("the turn");
        assert!(!n.off_road && n.corner.degrees > 60.0 && n.corner.at.y > 410.0, "{n:?}");
        // A road alone whose bend the route cuts is still none.
        let bend = [(0.0, 0.0), (0.0, 285.0), (-4.0, 296.0), (-15.0, 300.0), (-400.0, 300.0)];
        let cut = line(&[(0.0, 0.0), (0.0, 270.0), (-30.0, 300.0), (-400.0, 300.0)]);
        assert!(settled(&mut Guide::default(), &cut, cut.length() - 150.0, &roads(&[(&bend, 3.0)])).is_none());
        // And where it knows the lanes, but not the turn: that, and not the lane to it.
        let on_road = roads(&[(&before, 5.0), (&right, 3.0), (&[(0.0, 390.0), (-4.0, 405.0)], 3.0), (&street, 6.0)]);
        let n = settled(&mut Guide::default(), &r, r.length() - 250.0, &on_road).expect("the turn");
        assert!(!n.off_road && n.corner.degrees > 60.0 && n.corner.at.y > 410.0, "{n:?}");
        // Out of a car park onto a road: the way through that is no road.
        let way = [(0.0, 0.0), (0.0, 60.0), (-60.0, 60.0), (-60.0, 160.0), (-400.0, 160.0)];
        let r = line(&way);
        let on_road = roads(&[(&[(-400.0, 160.0), (400.0, 160.0)], 6.0)]);
        assert!(settled(&mut Guide::default(), &r, r.length() - 10.0, &on_road).is_some_and(|n| n.off_road));
    }

    #[test]
    fn a_turn_the_player_comes_to_another_way_is_a_new_one() {
        // As at -1048, -13 (2026-12-19): back on the other side of the road, and then the player drives
        // across to it from the west, so it is a right turn. Its arrows stood with their backs to them.
        let on_road = |_: Vec3| None;
        let back = line(&[(0.0, -200.0), (0.0, 0.0), (14.0, 3.0), (20.0, -10.0), (24.0, -200.0)]);
        let mut g = Guide::default();
        let a = settled(&mut g, &back, back.length() - 120.0, &on_road).unwrap();
        assert!(a.corner.turn().degrees.abs() > 130, "{a:?}");
        // Nearer, on the same road: the same one.
        let near = line(&[(0.0, -16.0), (0.0, 0.0), (14.0, 3.0), (20.0, -10.0), (24.0, -200.0)]);
        assert_eq!(g.next(&near, near.length(), &on_road).map(|n| n.id), Some(a.id));
        let west = line(&[(-30.0, 2.0), (0.0, 2.5), (14.0, 3.0), (20.0, -10.0), (24.0, -200.0)]);
        let b = settled(&mut g, &west, west.length(), &on_road).unwrap();
        assert!(b.id != a.id && (-120.0..-60.0).contains(&b.corner.degrees), "{b:?}");
        // The arrows face the player now.
        let eye = Vec3::new(-36.0, 2.0, 11.5);
        assert!(b.corner.signs.iter().filter(|s| s.seen(eye, false)).count() >= 6, "{b:?}");
        assert_eq!(g.next(&west, west.length() - 8.0, &on_road).map(|n| n.id), Some(b.id));
    }

    #[test]
    fn the_arrows_at_an_exit_stand_in_one_line() {
        // The ground between the roads is suddenly far wider, as where an island begins.
        let ramp = [(4.0, 400.0), (14.0, 480.0), (32.0, 560.0), (62.0, 640.0), (102.0, 710.0)];
        let mut way = alloc::vec![(0.0, 0.0), (0.0, 390.0)];
        way.extend(ramp);
        let on_road = roads(&[(&[(0.0, 0.0), (0.0, 490.0)], 7.0), (&[(-6.0, 490.0), (-6.0, 1500.0)], 7.0), (&ramp, 3.0)]);
        let r = line(&way);
        let n = settled(&mut Guide::default(), &r, r.length() - 100.0, &on_road).expect("the exit");
        for w in n.corner.signs.windows(3) {
            let (a, b) = (flat(w[1].at - w[0].at), flat(w[2].at - w[1].at));
            assert!(a.x * b.x + a.y * b.y > 0.9, "{n:?}");
        }
    }

    #[test]
    fn the_other_half_of_a_road_round_an_island_is_no_exit() {
        // As at -1330, -1850 and -2433, 556 (2026-12-19): a street that parts round an island after a
        // crossing, the player's half to the right. The road that goes on is the other way's.
        let street = [(0.0, 0.0), (0.0, 300.0)];
        for wide in [8.0, 12.0] {
            let mine = [(0.0, 300.0), (wide * 0.8, 330.0), (wide, 360.0), (wide, 900.0)];
            let theirs = [(-wide, 900.0), (-wide, 360.0), (-wide * 0.8, 330.0), (0.0, 300.0)];
            let straight = [(0.0, 900.0), (0.0, 300.0)];
            for theirs in [&theirs[..], &straight[..]] {
                let on_road = roads(&[(&street, 7.0), (&mine, 3.0), (theirs, 3.0), (&[(-200.0, 300.0), (200.0, 300.0)], 6.0)]);
                let mut way = street.to_vec();
                way.extend(&mine[1..]);
                let r = line(&way);
                let traffic = lanes(&[&street, &mine, theirs]);
                let mut g = Guide::default();
                let n = settled_with(&mut g, &r, r.length() - 200.0, &on_road, &traffic);
                assert!(n.is_none(), "{n:?} {:?}", g.news());
                // Also where the game doesn't tell which way the traffic goes.
                let mut g = Guide::default();
                let n = settled(&mut g, &r, r.length() - 200.0, &on_road);
                assert!(n.is_none(), "{n:?} {:?}", g.news());
            }
        }
    }

    #[test]
    fn a_long_exit_beside_the_road_is_one_where_the_traffic_says_so() {
        // A ramp that stays 14 m beside the motorway for 200 m.
        let ramp = [(4.0, 400.0), (14.0, 450.0), (16.0, 650.0), (60.0, 760.0), (160.0, 840.0)];
        let mut way = alloc::vec![(0.0, 0.0), (0.0, 390.0)];
        way.extend(ramp);
        let on_road = roads(&[(&MAIN, 7.0), (&ramp, 3.0)]);
        let r = line(&way);
        let n = settled_with(&mut Guide::default(), &r, r.length() - 250.0, &on_road, &lanes(&[&MAIN, &ramp])).expect("the exit");
        assert!(n.corner.turn().degrees == -45 && n.corner.at.y < 520.0, "{n:?}");
    }

    #[test]
    fn what_is_not_looked_at_yet_gives_no_exit_its_place() {
        // As at -1371, 609 (2026-12-19): a left turn, and behind it a road that parts. With many bends
        // before that the turn is not known at the first look, and the exit came up for good.
        let first = [(0.0, 0.0), (0.0, 200.0), (-200.0, 200.0), (-200.0, 400.0), (0.0, 400.0), (0.0, 600.0), (-200.0, 600.0), (-200.0, 800.0)];
        let cross = [(-400.0, 800.0), (200.0, 800.0)];
        let ramp = [(-260.0, 800.0), (-300.0, 806.0), (-360.0, 830.0), (-420.0, 880.0), (-460.0, 960.0)];
        let mut way = first.to_vec();
        way.extend(ramp);
        let on_road = roads(&[(&first, 5.0), (&cross, 5.0), (&[(-200.0, 800.0), (-900.0, 800.0)], 5.0), (&ramp, 3.0)]);
        let r = line(&way);
        let mut g = Guide::default();
        for _ in 0..40 {
            if let Some(n) = g.next(&r, r.length() - 900.0, &on_road) {
                assert!(n.corner.at.distance(Vec3::new(-200.0, 800.0, 10.0)) < 5.0 && n.corner.degrees > 0.0, "{n:?}");
            }
        }
        assert!(g.next(&r, r.length() - 900.0, &on_road).is_some());
    }

    #[test]
    fn back_the_way_it_came_is_always_a_turn_and_to_the_left() {
        // As at 1502 m (2026-12-19): back at an opening between the two halves of a road, where the game
        // knows no other road. And on one line, as on a street both ways share.
        for aside in [-9.0, 0.0, 9.0] {
            let way = [(0.0, 0.0), (0.0, 200.0), (aside, 200.5), (aside, 0.0), (aside - 100.0, 0.0)];
            let r = line(&way);
            let n = settled(&mut Guide::default(), &r, r.length() - 120.0, &roads(&[(&way, 5.0)])).expect("the turn back");
            assert!(n.corner.at.distance(Vec3::new(aside / 2.0, 200.0, 10.0)) < 8.0, "{aside}: {n:?}");
            assert_eq!(n.corner.turn().degrees, if aside > 0.0 { -180 } else { 180 }, "{aside}: {n:?}");
            assert!(n.corner.signs.len() >= 3 && !n.off_road, "{aside}: {n:?}");
        }
    }

    #[test]
    fn the_way_into_a_roundabout_is_no_turn() {
        // As at -1219, -1899 (2026-12-19): the road leans into the roundabout some 60 m before it, where
        // another one leads on.
        let (c, radius) = ((0.0, 200.0), 20.0);
        let ring = circle(c, radius, 0.0, 360.0);
        let (from, south, on, west, north) = (
            [(-200.0, -78.0), (0.0, 122.0)],
            [(0.0, 122.0), (0.0, 180.0)],
            [(0.0, 122.0), (60.0, 62.0)],
            [(-20.0, 200.0), (-250.0, 200.0)],
            [(0.0, 220.0), (0.0, 400.0)],
        );
        let on_road = roads(&[(&ring, 5.0), (&from, 5.0), (&south, 5.0), (&on, 5.0), (&west, 5.0), (&north, 5.0)]);
        let mut way = from.to_vec();
        way.push((0.0, 180.0));
        way.extend(circle(c, radius, -67.5, 180.0));
        way.extend([(-40.0, 200.0), (-250.0, 200.0)]);
        let r = line(&way);
        let n = settled(&mut Guide::default(), &r, r.length() - 180.0, &on_road).expect("the way out");
        assert!(n.corner.at.distance(Vec3::new(-20.0, 200.0, 10.0)) < 14.0 && n.corner.degrees < 0.0, "{n:?}");
        // A street corner that near to it is a turn all the same.
        let (street, on) = ([(-200.0, 122.0), (0.0, 122.0)], [(0.0, 122.0), (200.0, 122.0)]);
        let on_road = roads(&[(&ring, 5.0), (&street, 5.0), (&south, 5.0), (&on, 5.0), (&west, 5.0), (&north, 5.0)]);
        way[0] = street[0];
        let r = line(&way);
        let n = settled(&mut Guide::default(), &r, r.length() - 100.0, &on_road).expect("the corner");
        assert!(n.corner.at.distance(Vec3::new(0.0, 122.0, 10.0)) < 4.0 && n.corner.turn().degrees == 90, "{n:?}");
    }

    #[test]
    fn a_wide_crossing_is_no_roundabout() {
        let way = [(0.0, 0.0), (0.0, 185.0), (-4.0, 196.0), (-15.0, 200.0), (-200.0, 200.0)];
        let r = line(&way);
        let on_road = roads(&[(&[(0.0, 0.0), (0.0, 400.0)], 14.0), (&[(-200.0, 200.0), (200.0, 200.0)], 14.0)]);
        assert!(settled(&mut Guide::default(), &r, r.length() - 50.0, &on_road).is_some_and(|n| n.corner.turn().degrees == 90));
    }

    #[test]
    fn a_turn_is_settled_once() {
        // Left and at once right, and the route found again on the way through.
        let on_road = roads(&[(&[(0.0, 0.0), (0.0, 400.0)], 5.0), (&[(-200.0, 200.0), (200.0, 200.0)], 5.0), (&[(-40.0, 100.0), (-40.0, 400.0)], 5.0)]);
        let r = line(&[(0.0, 0.0), (0.0, 200.0), (-40.0, 200.0), (-40.0, 400.0)]);
        let mut g = Guide::default();
        let a = settled(&mut g, &r, r.length() - 100.0, &on_road).unwrap();
        assert!(a.corner.degrees > 0.0);
        let again = line(&[(1.0, 190.0), (-3.0, 198.0), (-12.0, 200.0), (-40.0, 200.0), (-40.0, 400.0)]);
        assert_eq!(g.next(&again, again.length(), &on_road).map(|n| n.id), Some(a.id));
        // Through it: the next one comes at once, and not the end of the first.
        let b = settled(&mut g, &again, 230.0, &on_road).unwrap();
        assert!(b.corner.degrees < 0.0 && b.id != a.id && b.corner.at.distance(Vec3::new(-40.0, 200.0, 10.0)) < 3.0, "{b:?}");
        // Another way altogether: what there was is gone.
        let other = line(&[(1.0, 190.0), (0.0, 400.0)]);
        assert!(settled(&mut g, &other, other.length(), &on_road).is_none());
    }

    #[test]
    fn a_route_that_turns_back_at_one_place_is_no_roundabout() {
        // As at -1502, -1687 (2026-12-19): out of its lane to a place on the road, and from there back on
        // nearly the same line. Three of its places lie on a circle, with road nearly all round it.
        for i in 0..3i32.pow(6) {
            let d = |k: u32| ((i / 3i32.pow(k)) % 3 - 1) as f32 * 1.5;
            let way = [
                (-1567.0, -1673.0),
                (-1534.0, -1684.0),
                (-1502.0 + d(0), -1688.5 + d(1)),
                (-1490.0 + d(2), -1696.0 + d(3)),
                (-1502.0 + d(4), -1687.0 + d(5)),
                (-1528.0, -1674.0),
                (-1541.0, -1669.0),
                (-1546.0, -1650.0),
                (-1572.0, -1632.0),
            ];
            let r = line(&way);
            let b = r.next_bend(170.0, 100.0).unwrap();
            // Only the middle is no road.
            let first = core::cell::Cell::new(true);
            assert!(r.ring(&b, &|_| Some(!first.replace(false))).is_none(), "{way:?} {b:?}");
            for on_road in [&(|_| None) as OnRoad<'_>, &|_| Some(true)] {
                let n = settled(&mut Guide::default(), &r, 170.0, on_road).expect("the turn back");
                assert!(n.corner.turn().degrees == 180 && n.corner.at.distance(r.at(b.middle)) < 1.0, "{way:?} {n:?}");
                // The player comes down the road and sees them all point to the left.
                let eye = r.at(n.corner.left + 35.0) + Vec3::new(0.0, 0.0, 1.5);
                assert!(n.corner.signs.iter().filter(|s| s.seen(eye, false)).count() >= 6, "{way:?} {n:?}");
            }
        }
    }

    #[test]
    fn a_road_that_parts_right_at_the_routes_bend_is_no_island() {
        // As at -1490, -1668 (2026-12-19): the route bends off to the left right where the roads part, so
        // there is nothing beside it to look at. It was taken for the other way's half.
        let way = [(0.0, 0.0), (0.0, 300.0), (-6.0, 320.0), (-40.0, 338.0), (-300.0, 380.0)];
        let on = [(0.0, 300.0), (0.0, 600.0)];
        let on_road = roads(&[(&way, 4.0), (&on, 4.0)]);
        let r = line(&way);
        let there = r.length() - 312.0;
        assert!(r.next_bend(there - 5.0, HALF_TO).is_some_and(|b| b.total > 0.0 && b.start > there - HALF_FROM));
        assert!(!r.beside(there, -1.0, &on_road, &|_| None).half);
        assert!(!r.beside(there, -1.0, &on_road, &lanes(&[&way, &on])).half);
        // A bend to the side the other road is on isn't away from it.
        assert!(r.beside(there, 1.0, &on_road, &|_| None).half);
    }

    #[test]
    fn traffic_the_routes_way_beside_it_is_no_other_half() {
        // As at -1545, -1666 (2026-12-19): off the street onto a way the game knows no traffic on.
        let (street, off) = ([(0.0, 0.0), (0.0, 600.0)], [(0.0, 300.0), (17.0, 330.0), (17.0, 600.0)]);
        let on_road = roads(&[(&street, 5.0), (&off, 4.0)]);
        let r = line(&[(0.0, 0.0), (0.0, 300.0), (17.0, 330.0), (17.0, 600.0)]);
        let there = r.length() - 325.0;
        assert!(r.beside(there, 1.0, &on_road, &|_| None).half, "the game says nothing of either");
        assert!(!r.beside(there, 1.0, &on_road, &lanes(&[&street])).half);
        let back = [(0.0, 600.0), (0.0, 0.0)];
        assert!(r.beside(there, 1.0, &on_road, &lanes(&[&back, &off])).half);
    }

    #[test]
    fn a_lane_round_the_corner_onto_a_wide_road_is_an_exit() {
        // As at -1141, -1061 (2026-12-19, "Keep Right"): a lane of its own leaves the street before the
        // crossing and comes round, too wide to be a bend, onto a road with two halves. The other half of
        // that one was taken for the other half of the street, and there were no arrows.
        for (radius, middle) in [(50.0, 24.0), (60.0, 24.0), (60.0, 20.0), (90.0, 28.0), (60.0, 0.0)] {
            let y = 420.0;
            let street = [(0.0, 0.0), (0.0, 900.0)];
            let lane: Vec<(f32, f32)> =
                (0..=18).map(|i| (i as f32 * 5.0f32).to_radians()).map(|a| (radius - radius * a.cos(), y - radius + radius * a.sin())).collect();
            let (mine, theirs) = ([(-400.0, y), (900.0, y)], [(900.0, y + middle), (-400.0, y + middle)]);
            let mut way = alloc::vec![(0.0, 0.0)];
            way.extend(&lane);
            way.push((800.0, y));
            for mirror in [1.0, -1.0] {
                let turn = |l: &[(f32, f32)]| l.iter().map(|p| (p.0 * mirror, p.1)).collect::<Vec<_>>();
                let (street, lane, mine, theirs, way) = (turn(&street), turn(&lane), turn(&mine), turn(&theirs), turn(&way));
                let on_road = roads(&[(&street, 5.0), (&lane, 3.0), (&mine, 4.0), (&theirs, 4.0)]);
                let r = line(&way);
                assert!(r.next_bend(r.length() - 200.0, 400.0).is_none(), "no bend of its own");
                let known = lanes(&[&street, &lane, &mine, &theirs]);
                for traffic in [&known as Traffic<'_>, &|_| None] {
                    let mut g = Guide::default();
                    let n = settled_with(&mut g, &r, r.length() - 200.0, &on_road, traffic);
                    let news = g.news();
                    let n = n.unwrap_or_else(|| panic!("{radius} {middle} {mirror}: {news:?}"));
                    assert_eq!(n.corner.turn().degrees, if mirror > 0.0 { -45 } else { 45 }, "{n:?}");
                    assert!((y - radius..y).contains(&n.corner.at.y) && !n.off_road, "{n:?}");
                    // The player comes up the street and sees them.
                    let eye = Vec3::new(0.0, n.corner.at.y - 45.0, 11.5);
                    assert!(n.corner.signs.iter().filter(|s| s.seen(eye, false)).count() >= 5, "{n:?}");
                }
            }
        }
    }

    #[test]
    fn an_island_in_a_bend_is_no_exit() {
        // The street parts round an island and bends away to the right there, its other half with it.
        let bend = |radius: f32| (0..=12).map(move |i| (i as f32 * 7.5f32).to_radians()).map(move |a| (100.0 - radius * a.cos(), 320.0 + radius * a.sin()));
        let mine: Vec<(f32, f32)> = [(0.0, 300.0)].into_iter().chain(bend(93.0)).collect();
        let mut theirs: Vec<(f32, f32)> = [(0.0, 300.0)].into_iter().chain(bend(107.0)).collect();
        theirs.reverse();
        let street = [(0.0, 0.0), (0.0, 300.0)];
        let mut way = street.to_vec();
        way.extend(&mine[1..]);
        let on_road = roads(&[(&street, 7.0), (&mine, 3.5), (&theirs, 3.5)]);
        let r = line(&way);
        let there = r.length() - 320.0;
        assert!(r.turned(there, there - 100.0) < -35.0);
        assert!(r.beside(there, 1.0, &on_road, &|_| None).half);
        assert!(r.beside(there, 1.0, &on_road, &lanes(&[&street, &mine, &theirs])).half);
    }

    #[test]
    fn across_to_the_road_beside_it_is_a_turn() {
        // As at 1197, 2003 (2026-12-19, "Turn Left 8 m"): left across the other half of the road and at once
        // right, onto the road along the car park. The player was told of the turn after that only.
        for leg in [14.0, 17.0, 20.0, 26.0] {
            let (mine, theirs, beside) = ([(0.0, 0.0), (0.0, 900.0)], [(-leg / 2.0, 900.0), (-leg / 2.0, 0.0)], [(-leg, 300.0), (-leg, 430.0), (-200.0, 430.0)]);
            let (across, ahead) = ([(0.0, 300.0), (-leg, 300.0)], [(-leg, 430.0), (-leg, 700.0)]);
            let on_road = roads(&[(&mine, 3.0), (&theirs, 3.0), (&across, 4.0), (&beside, 3.0), (&ahead, 3.0)]);
            let r = line(&[(0.0, 0.0), (0.0, 300.0), (-leg, 300.0), (-leg, 430.0), (-200.0, 430.0)]);
            let traffic = lanes(&[&mine, &theirs, &across, &beside]);
            let mut g = Guide::default();
            let a = settled_with(&mut g, &r, r.length() - 220.0, &on_road, &traffic).expect("the turn");
            assert!(!a.off_road && a.corner.degrees > 60.0 && a.corner.at.distance(Vec3::new(0.0, 300.0, 10.0)) < 3.0, "{leg}: {a:?}");
            // Standing right before it: still that one.
            assert_eq!(g.next_with(&r, r.length() - 292.0, &on_road, &traffic).map(|n| n.id), Some(a.id), "{leg}");
            // Through it, and through the right turn too: the left turn after them.
            let c = settled_with(&mut g, &r, r.length() - 300.0 - leg - 40.0, &on_road, &traffic).expect("the next turn");
            assert!(c.corner.degrees > 60.0 && (c.corner.at.y - 430.0).abs() < 3.0, "{leg}: {c:?}");
        }
    }

    /// Two corners close together, the second back the other way: every look on from a bend goes on.
    /// (Some of them were found again and again from the same place, and the game stood still.)
    #[test]
    fn every_look_from_a_bend_goes_on() {
        let shape = |one: f32, back: f32, apart: f32, on: f32| {
            let turn = |p: (f32, f32), heading: f32, long: f32| (p.0 - long * heading.to_radians().sin(), p.1 + long * heading.to_radians().cos());
            let a = (0.0, 100.0);
            let b = turn(a, one, apart);
            line(&[(0.0, 0.0), a, b, turn(b, one - back, on)])
        };
        let (mut shapes, mut bends, mut stood) = (0, 0, Vec::new());
        for one in (60..=140).step_by(4) {
            for back in (40..=100).step_by(5) {
                for apart in [5.0, 6.0, 7.0, 8.0, 9.4, 10.5] {
                    for on in [60.0, 61.3, 62.6, 63.9] {
                        let r = shape(one as f32, back as f32, apart, on);
                        shapes += 1;
                        let mut at = r.length();
                        while let Some(b) = r.next_bend(at, 1500.0) {
                            bends += 1;
                            let next = b.past(at);
                            if next >= at {
                                stood.push((one, back, apart, on));
                                break;
                            }
                            at = next;
                        }
                    }
                }
            }
        }
        assert!(stood.is_empty(), "{} of {shapes} ({bends} bends), {:?}", stood.len(), &stood[..stood.len().min(5)]);
        // The guide itself, with only the road's own way there.
        for (one, back, apart, on) in [(112.0, 75.0, 10.5, 60.0), (108.0, 70.0, 10.5, 60.0)] {
            let r = shape(one, back, apart, on);
            settled(&mut Guide::default(), &r, r.length() - 5.0, &|p| Some(r.near(p, r.length() / 2.0, 1000.0).1 < 4.0));
        }
    }
}
