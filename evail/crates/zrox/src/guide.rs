//! Which way to go next on a GPS route: the one turn the directions and the big arrows are about.
//! It is settled when it is first seen and stays until the player is past it, also when the game
//! finds the route again from where they are. Only where there is a way to choose: a corner another
//! road leads on from, and an exit, where the road goes on and the route leaves it at however small
//! an angle. A roundabout is one turn, the one out of it. No calls into the game: whether a place is
//! on a road is asked of the caller.

use alloc::vec::Vec;

use zrox_rt::math::{heading_of, look_direction, wrap_angle, Rotation, Vec3};

use crate::route::{flat, Bend, Corner, OnRoad, Route, Sign, CHORD, TURN_AHEAD};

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
/// A lane of its own for a turn begins no farther from that than this: the turn is what is told.
const LANE: f32 = 80.0;
/// Another road leads on from a corner when it is there at all of these distances, in a direction
/// this many degrees off from both the route's own ways.
const WAYS: [f32; 3] = [24.0, 14.0, 30.0];
const WAYS_OFF: f32 = 40.0;
/// A roundabout's least and greatest radius, metres.
const RING: (f32, f32) = (7.0, 60.0);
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
        let me = r.at(left);
        self.settle(r, left);
        if self.passed.is_some_and(|(at, _)| at.distance(me) > TAIL + 15.0) {
            self.passed = None;
        }
        self.looks = LOOKS_AT_ONCE;
        self.look_for_forks(r, left, on_road);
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
        let turn = self.turn(r, left, on_road);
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
        self.next = Some(Next { id, out: r.at(corner.left - OUT), seen_at: left - corner.left, corner, off_road });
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
        if self.known.len() >= 24 {
            self.known.remove(0);
        }
        self.known.push((at, side, ways, off));
        Some(ways)
    }

    /// The first bend where there is a way to choose, and whether it is on no road.
    fn turn(&mut self, r: &Route, left: f32, on_road: OnRoad<'_>) -> Option<(Corner, bool)> {
        let mut at = left;
        while let Some(b) = r.next_bend(at, TURN_AHEAD - (left - at)) {
            at = b.end.min(b.middle - 5.0);
            if self.is_tail(r.at(b.middle), b.total) {
                continue;
            }
            let ways = self.ways(r, &b, left, on_road)?;
            if let Ways::Ring(c, radius) = ways {
                // The one turn of a roundabout: the way out.
                match r.out_of(c, radius, &b) {
                    Some(out) if !self.is_tail(out.at, out.degrees) => return Some((out, false)),
                    Some(out) => at = at.min(out.bend.end),
                    None => {}
                }
                continue;
            }
            if ways == Ways::One {
                continue;
            }
            let following = r.next_bend(at, INTO_RING);
            // Into a roundabout there is only one way.
            let into_ring = match &following {
                Some(n) => match self.ways(r, n, left, on_road)? {
                    Ways::Ring(c, radius) => b.total.abs() < INTO_TURN || c.distance(Vec3 { z: c.z, ..r.at(b.middle) }) < radius + AT_RING,
                    _ => false,
                },
                None => false,
            };
            if into_ring {
                continue;
            }
            let Some(mut c) = r.corner(&b, &|_| None) else { continue };
            if following.is_some_and(|n| c.left - n.middle < CLOSE) {
                c.until = c.until.max(c.left - 5.0);
            }
            return Some((c, ways == Ways::NoRoad));
        }
        None
    }

    /// Looks for exits a little farther on, as far as they are looked for.
    fn look_for_forks(&mut self, r: &Route, left: f32, on_road: OnRoad<'_>) {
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
            if let Some(f) = r.fork(l, on_road) {
                l = l.min(f.left - 20.0);
                self.forks.push(f);
            }
            self.looked = Some((l, r.at(l)));
            l -= 0.1;
        }
    }
}

impl Route {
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
        self.corner(&Bend { start: middle + 4.0, end: middle - 12.0, total, counted: middle + 4.0, middle }, &|_| None)
    }

    /// Whether another road leads on from `b`.
    fn ways(&self, b: &Bend, on_road: OnRoad<'_>) -> Ways {
        let p = self.at(b.middle);
        let mut road = false;
        for d in [22.0, 0.0, -22.0] {
            match on_road(self.at(b.middle + d)) {
                Some(on) => road |= on,
                None => return Ways::Choice,
            }
        }
        if !road {
            return Ways::NoRoad;
        }
        let (back, on) = (self.at(b.middle + 28.0) - p, self.at(b.middle - 28.0) - p);
        let own = |d: Vec3, way: Vec3| {
            let long = Vec3::new(way.x, way.y, 0.0).length();
            long > 1.0 && (d.x * way.x + d.y * way.y) / long > toward(WAYS_OFF).y
        };
        let other = (0..60).map(|i| toward(i as f32 * 6.0)).any(|d| !own(d, back) && !own(d, on) && WAYS.iter().all(|&m| on_road(p + d * m) == Some(true)));
        if other { Ways::Choice } else { Ways::One }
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

    /// The exit the route takes after the place `l`, if it does: the road goes on, much as it went
    /// before, and the route leaves it.
    fn fork(&self, l: f32, on_road: OnRoad<'_>) -> Option<Corner> {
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
                    Some(_) if sure == FORK_SURE => return first.and_then(|(there, side)| self.exit(there, side, on_road)),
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
                off = begins + (wide / 2.0).min(2.0) - 0.5;
            }
            signs.push(Sign { at: self.at(l) + n * off, heading: wrap_angle(into + (side * FORK_TURNED).to_radians()) });
        }
        // The way out is on the other side.
        let total = -30.0 * side;
        let bend = Bend { start: left + 15.0, end: left - 40.0, total, counted: left + 20.0, middle: left };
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
        for _ in 0..30 {
            g.next(r, left, on_road);
        }
        g.next(r, left, on_road).cloned()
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
        let mut g = Guide::default();
        let n = settled(&mut g, &r, r.length() - 150.0, &on_road).expect("the turn");
        assert!(!g.forks.is_empty(), "the lane is seen");
        assert!(n.corner.turn().degrees == -90 && n.corner.at.distance(Vec3::new(11.0, 400.0, 10.0)) < 4.0, "{n:?}");
        // All the way there, from the first look on.
        let mut g = Guide::default();
        let mut left = r.length() - 100.0;
        while left > n.corner.left + 5.0 {
            if let Some(m) = g.next(&r, left, &on_road) {
                assert!(m.corner.at.distance(n.corner.at) < 4.0, "{left:.0} m left: {m:?}");
            }
            left -= 2.5;
        }
        // The same lane with the crossing far off is an exit.
        let way = [(0.0, 0.0), (0.0, 325.0), (11.0, 345.0), (11.0, 600.0), (300.0, 600.0)];
        let on_road = roads(&[(&MAIN, 5.0), (&way[1..], 2.5), (&[(-300.0, 600.0), (300.0, 600.0)], 5.0)]);
        let r = line(&way);
        let n = settled(&mut Guide::default(), &r, r.length() - 150.0, &on_road).expect("the exit");
        assert!(n.corner.turn().degrees == -45 && n.corner.at.y < 420.0, "{n:?}");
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
}
