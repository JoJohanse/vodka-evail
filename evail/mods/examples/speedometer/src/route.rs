//! The GPS route (2026-12-18), as the map has it: directions above the gauge (Route in HUD), and in
//! the world (Route in world) a row of big arrows at the next turn, as in the game's own races, with a
//! pin up in the air at the goal. Both are made of the game's own race chevrons, in the route's own
//! colour on the map. Which turn is the next one, the directions and the arrows have from the same
//! place (`zrox::guide`): only where there is a way to choose, exits too, and one turn at a time. A
//! row stands still; it comes up the earlier the faster the player drives, and stays until they are
//! past it. At a street corner it starts at the edge of the road the player comes in on and sweeps
//! across to the far side; at an exit it stands between the two roads. None on driveways and in the
//! last metres, where the pin is. A slow player who faces across the route gets a row where they meet
//! it. An arrow shows only from its front: from behind it would point the wrong way, and one right
//! beside the player would cover the screen. Only in vehicles that use the roads, never in cutscenes.
use alloc::vec::Vec;

use core::f32::consts::{FRAC_PI_2, PI};
use zrox::guide::{Guide, Next};
use zrox::route::{self, Corner, Route};
use zrox::speedo::{self, Directions};
use zrox::{Game, Script, Vec3};

use crate::natives;

/// How often the route is looked at, ms (the timer may run more often).
const EVERY_MS: u64 = 100;
/// The arrows at a turn: how tall they are, how much taller at high speed (they come up farther off
/// then), and their middle's height above the road against that.
const SIGN: f32 = 2.2;
const SIGN_FAST: f32 = 0.4;
const SIGN_UP: f32 = 0.91;
/// Arrows for a player who faces another way: only below this speed (m/s), and only when that has
/// gone on for this long, ms.
const LEAD_SPEED: f32 = 6.0;
const LEAD_MS: u64 = 600;
/// The pin: how tall its beam is, and how far off it shows, metres.
const BEAM: f32 = 55.0;
const PIN_FAR: f32 = 900.0;
const PIN_NEAR: f32 = 9.0;
/// No arrows with fewer metres left than this at the turn: the pin is there.
const GOAL: f32 = 35.0;
/// The player is off the route: no arrows (the game is finding a new one).
const OFF_ROUTE: f32 = 60.0;
/// The game takes the route away for a moment when it finds a new one: what shows stays this long.
const HOLD_MS: u64 = 1200;
/// What the game answers for a colour name it doesn't know.
const NO_COLOR: u32 = 0x00_FF00;
/// The chevron's own measures: half its width, how thick it is and where the middle of that is, how
/// broad its arms are, how much farther back they end than they start, and where they start.
const HALF: f32 = 0.499;
const THICK: f32 = 0.158;
const BACK: f32 = 0.096;
const ARM: f32 = 0.42;
const SWEEP: f32 = 0.24;
const START: f32 = 0.126;

struct Sign {
    at: Vec3,
    heading: f32,
    /// The road's height there, once its collision was loaded.
    ground: Option<f32>,
    marker: Option<i32>,
    /// Whether the player is to see it from where they are.
    seen: bool,
}

impl Sign {
    fn place(&self) -> route::Sign {
        route::Sign { at: self.at, heading: self.heading }
    }
}

/// The arrows at one turn.
struct Row {
    /// The turn's number ([`Next::id`]).
    id: u32,
    corner: Corner,
    color: u32,
    size: f32,
    signs: Vec<Sign>,
}

impl Row {
    /// `from`: where on the way to the turn the arrows are to stand apart for the player.
    fn new(id: u32, corner: Corner, color: u32, speed: f32, from: Vec3) -> Row {
        let size = SIGN * (1.0 + SIGN_FAST * (speed / 45.0).min(1.0));
        let signs = route::spread(&corner.signs, from, size);
        let signs = signs.iter().map(|s| Sign { at: s.at, heading: s.heading, ground: None, marker: None, seen: false }).collect();
        Row { id, corner, color, size, signs }
    }

    /// Takes the arrows away that a player with their eyes at `eye` would see from behind or right
    /// beside them; they come back when that has changed.
    fn look(&mut self, g: &Game<'_>, script: Script<'_>, eye: Vec3) {
        for s in &mut self.signs {
            s.seen = s.place().seen(eye, s.seen);
            if !s.seen && s.marker.is_some() {
                remove(g, Some(script), s.marker.take().into_iter());
                s.ground = None;
            }
        }
    }

    /// Puts up the arrows that aren't yet, and those again whose road has another height than the
    /// route says. `false`: the game has no room for more.
    fn put(&mut self, g: &Game<'_>, script: Script<'_>) -> bool {
        // The tip is up in the model: turned a quarter it points right, or left.
        let quarter = if self.corner.degrees < 0.0 { FRAC_PI_2 } else { -FRAC_PI_2 };
        for s in self.signs.iter_mut().filter(|s| s.seen) {
            if s.ground.is_some() {
                continue;
            }
            let ground = g.ground_below(s.at + Vec3::new(0.0, 0.0, 3.0)).filter(|z| (z - s.at.z).abs() < 4.0);
            if s.marker.is_some() {
                let Some(z) = ground else { continue };
                s.ground = ground;
                if (z - s.at.z).abs() < 0.2 {
                    continue;
                }
            }
            let at = Vec3::new(s.at.x, s.at.y, ground.unwrap_or(s.at.z) + self.size * SIGN_UP);
            let made = script.run_as(|| natives::create_chevron(g, at, [0.0, quarter, s.heading], [self.size; 3], self.color)).flatten();
            if made.is_none() {
                return false;
            }
            remove(g, Some(script), s.marker.take().into_iter());
            s.marker = made;
            s.ground = ground;
        }
        true
    }

    fn markers(&self) -> impl Iterator<Item = i32> + '_ {
        self.signs.iter().filter_map(|s| s.marker)
    }
}

/// The arrows for a slow player who faces across the route, where they meet it.
struct Lead {
    row: Row,
    /// How many metres are left where they meet it.
    on: f32,
}

struct Pin {
    at: Vec3,
    color: u32,
    /// From where it was made: the way to it and how far off, as it faces the player and is made
    /// bigger far off.
    heading: f32,
    away: f32,
    markers: Vec<i32>,
}

#[derive(Default)]
pub struct State {
    guide: Guide,
    row: Option<Row>,
    lead: Option<Lead>,
    /// Since when the player faces another way than the route leads, and when they last did.
    lead_since: Option<u64>,
    lead_last: u64,
    /// Not tried again before this, when no arrows could be put up for them.
    lead_wait: u64,
    /// The speed the arrows' reach goes by (m/s).
    speed: f32,
    pin: Option<Pin>,
    /// The game's script the markers belong to, by its id: a marker always belongs to one, and is
    /// taken away when that script ends.
    owner: Option<u32>,
    last_ms: u64,
    /// When there last was a route.
    seen_ms: u64,
    /// The colour last looked up and what it is.
    color: Option<(u32, u32)>,
    /// What was last logged: the slot and colour of the route.
    told: Option<(usize, u32)>,
    /// The game refused a marker: not tried again until this time (it has 64, its races use them).
    wait_until: u64,
    /// x3GPS's arrows show the way.
    theirs: bool,
}

impl State {
    /// Takes everything in the world away.
    pub fn clear(&mut self, g: &Game<'_>) {
        self.lead_since = None;
        if self.row.is_none() && self.pin.is_none() && self.lead.is_none() {
            return;
        }
        let owner = self.owner(g);
        if let Some(r) = self.row.take() {
            remove(g, owner, r.markers());
        }
        if let Some(l) = self.lead.take() {
            remove(g, owner, l.row.markers());
        }
        if let Some(p) = self.pin.take() {
            remove(g, owner, p.markers.into_iter());
        }
    }

    /// Takes the arrows away, but not the pin.
    fn clear_rows(&mut self, g: &Game<'_>) {
        self.lead_since = None;
        if self.row.is_none() && self.lead.is_none() {
            return;
        }
        let owner = self.owner(g);
        for row in self.row.take().into_iter().chain(self.lead.take().map(|l| l.row)) {
            remove(g, owner, row.markers());
        }
    }

    /// The script the markers belong to: the oldest one running, as that is the one that stays.
    /// When the last one has ended, its markers went with it.
    fn owner<'g>(&mut self, g: &'g Game<'_>) -> Option<Script<'g>> {
        let able = || g.scripts().into_iter().filter(Script::can_own);
        if let Some(s) = self.owner.and_then(|id| able().find(|s| s.id() == id)) {
            return Some(s);
        }
        self.row = None;
        self.lead = None;
        self.pin = None;
        let s = able().min_by_key(Script::id);
        self.owner = s.map(|s| s.id());
        if let Some(s) = s {
            zrox::log!("route: the arrows belong to script {:#010X}, number {}", s.name_hash(), s.id());
        }
        s
    }

    fn rgb(&mut self, g: &Game<'_>, name: u32) -> u32 {
        if let Some((_, rgb)) = self.color.filter(|c| c.0 == name) {
            return rgb;
        }
        let rgb = natives::color_from_name(g, name).filter(|&c| c != 0 && c != NO_COLOR).unwrap_or(0xFF_FFFF);
        self.color = Some((name, rgb));
        rgb
    }

    /// The game had no room for a marker.
    fn full(&mut self, now: u64) {
        let up = self.row.iter().flat_map(|r| &r.signs).filter(|s| s.marker.is_some()).count();
        zrox::log!("route: the game has no room for more markers ({up} arrows up)");
        self.wait_until = now + 2000;
    }

    /// The arrows at the next turn, and those for a player who faces across the route.
    #[allow(clippy::too_many_arguments)]
    fn signs(&mut self, g: &Game<'_>, now: u64, r: &Route, left: f32, drive: &Drive, color: u32, next: Option<&Next>) {
        let Some(script) = self.owner(g) else { return };
        // Up when it is within reach, and then for as long as it is the next one, however slow the
        // player gets.
        let up = self.row.as_ref().map(|row| row.id);
        let reach = route::reach(self.speed);
        let wanted = next.filter(|n| !n.off_road && n.corner.left > GOAL && (up == Some(n.id) || left - n.corner.left <= reach));
        let on = self.lead(g, now, script, r, left, drive, color, wanted.map(|n| &n.corner));
        // What the arrows in front of the player lead past isn't shown.
        let wanted = wanted.filter(|n| on.is_none_or(|on| n.corner.left < on));
        if let Some(row) = self.row.take_if(|row| row.color != color || wanted.is_none_or(|n| n.id != row.id)) {
            remove(g, Some(script), row.markers());
        }
        if let Some(n) = wanted.filter(|_| self.row.is_none()) {
            let c = &n.corner;
            let row = Row::new(n.id, c.clone(), color, drive.speed, r.at(c.left + route::SIGN_EYE));
            zrox::log!(
                "route: arrows at {:.0}, {:.0}: {:.0} degrees, {:.0} m ahead at {:.0} km/h, {} of them",
                c.at.x,
                c.at.y,
                c.degrees,
                left - c.left,
                drive.speed * 3.6,
                row.signs.len()
            );
            // The route's own points there, so a turn that is told wrong can be looked into from the log.
            let mut line = alloc::string::String::new();
            for p in r.points(c.left + 90.0, c.left - 90.0).take(40) {
                line += &alloc::format!(" {:.0},{:.0}", p.x, p.y);
            }
            zrox::log!("route: its points there:{line}");
            self.row = Some(row);
        }
        for row in self.row.iter_mut().chain(self.lead.iter_mut().map(|l| &mut l.row)) {
            row.look(g, script, drive.eye);
        }
        if now < self.wait_until {
            return;
        }
        let mut rows = self.row.iter_mut().chain(self.lead.iter_mut().map(|l| &mut l.row));
        if !rows.all(|row| row.put(g, script)) {
            self.full(now);
        }
    }

    /// The arrows for a slow player who faces across the route: where they meet it. While they are
    /// up: how many metres are left there.
    #[allow(clippy::too_many_arguments)]
    fn lead(&mut self, g: &Game<'_>, now: u64, script: Script<'_>, r: &Route, left: f32, drive: &Drive, color: u32, wanted: Option<&Corner>) -> Option<f32> {
        // A turn's own arrows, in front of the player, are enough.
        let seen = |c: &Corner| {
            let to = c.center() - drive.me;
            let ahead = zrox::wrap_angle(zrox::heading_of(to) - drive.facing).abs() < 0.95;
            let front = c.signs.iter().filter(|s| s.seen(drive.eye, true)).count() >= 3;
            (ahead && front && to.length() < 80.0) || (c.at.distance(drive.me) < 20.0 && c.degrees.abs() < 130.0)
        };
        let slow = drive.speed < LEAD_SPEED && !wanted.is_some_and(seen);
        let found = if slow { r.lead(left, drive.me, drive.facing, &|_| None) } else { None };
        match &found {
            Some(_) => {
                self.lead_last = now;
                self.lead_since.get_or_insert(now);
            }
            None if now > self.lead_last + LEAD_MS => {
                self.lead_since = None;
                if let Some(l) = self.lead.take() {
                    remove(g, Some(script), l.row.markers());
                }
            }
            None => {}
        }
        let Some((c, on)) = found.filter(|_| self.lead_since.is_some_and(|s| now >= s + LEAD_MS)) else {
            return self.lead.as_ref().map(|l| l.on);
        };
        // It stands still while the player turns a little: made again only where they meet the route
        // somewhere else.
        if let Some(l) = self.lead.as_mut().filter(|l| l.row.color == color && l.row.corner.at.distance(c.at) < 8.0 && l.row.corner.degrees * c.degrees > 0.0) {
            l.on = on;
            return Some(on);
        }
        if let Some(l) = self.lead.take() {
            remove(g, Some(script), l.row.markers());
        }
        if now < self.lead_wait {
            return None;
        }
        self.lead_wait = now + 800;
        // Only the arrows that no wall hides from the player.
        let mut c = c;
        let (eye, all) = (drive.me + Vec3::new(0.0, 0.0, 1.3), c.signs.len());
        c.signs.retain(|s| matches!(g.raycast(eye, s.at + Vec3::new(0.0, 0.0, 2.0), zrox::query::Hits::MAP, None), Ok(None)));
        zrox::log!(
            "route: arrows where the player meets it at {:.0}, {:.0}: {:.0} degrees, {} of {all} in sight",
            c.at.x,
            c.at.y,
            c.degrees,
            c.signs.len()
        );
        if c.signs.len() < 6 {
            return None;
        }
        self.lead = Some(Lead { row: Row::new(0, c, color, 0.0, drive.me), on });
        Some(on)
    }

    /// The pin at the goal: a beam of light, and a mark on top of it.
    fn pin(&mut self, g: &Game<'_>, now: u64, goal: Vec3, me: Vec3, color: u32) {
        let Some(script) = self.owner(g) else { return };
        let way = Vec3::new(goal.x - me.x, goal.y - me.y, 0.0);
        let away = way.length();
        // A little farther off before it comes back, so it doesn't blink at the limit.
        let (near, far) = if self.pin.is_some() { (PIN_NEAR, PIN_FAR + 30.0) } else { (PIN_NEAR + 4.0, PIN_FAR) };
        if !(near..=far).contains(&away) {
            if let Some(p) = self.pin.take() {
                remove(g, Some(script), p.markers.into_iter());
            }
            return;
        }
        let heading = zrox::heading_of(way);
        let ground = g.ground_below(goal + Vec3::new(0.0, 0.0, 4.0)).filter(|z| (z - goal.z).abs() < 12.0);
        let at = Vec3::new(goal.x, goal.y, ground.unwrap_or(goal.z));
        let first = self.pin.is_none();
        if let Some(p) = &self.pin {
            let turned = zrox::wrap_angle(heading - p.heading).abs();
            if p.color == color && p.at.distance(at) < 1.0 && turned < 0.25 && (0.8..1.25).contains(&(away / p.away)) {
                return;
            }
        }
        if now < self.wait_until {
            return;
        }
        // The beam is one arm of a chevron on its side, drawn out (the other arm is under the ground),
        // and turned a little as the arm leans. The mark is two chevrons pushed together, one tip up
        // and one tip down, with an opening in the middle.
        let toward = Vec3::new(way.x / away, way.y / away, 0.0);
        let right = Vec3::new(toward.y, -toward.x, 0.0);
        let wide = (away * 0.006).clamp(0.6, 3.0);
        let (tall, along, thick) = (BEAM / HALF, wide / ARM, wide / THICK);
        let lean = SWEEP * along / BEAM;
        let mark = (away / 45.0).clamp(3.6, 8.0);
        let top = at + Vec3::new(0.0, 0.0, BEAM + mark * 0.35);
        let parts = [
            (at + toward * (BACK * thick) - right * (START * along), FRAC_PI_2 + lean, [tall, thick, along]),
            (top + Vec3::new(0.0, 0.0, 0.137 * mark), 0.0, [mark; 3]),
            (top - Vec3::new(0.0, 0.0, 0.137 * mark), PI, [mark; 3]),
        ];
        let mut markers = Vec::new();
        for (at, roll, scale) in parts {
            match script.run_as(|| natives::create_chevron(g, at, [0.0, roll, heading], scale, color)).flatten() {
                Some(m) => markers.push(m),
                None => {
                    remove(g, Some(script), markers.into_iter());
                    self.full(now);
                    return;
                }
            }
        }
        if first {
            zrox::log!("route: the pin at {:.0}, {:.0}, {:.1}, {away:.0} m off", at.x, at.y, at.z);
        }
        if let Some(old) = self.pin.replace(Pin { at, color, heading, away, markers }) {
            remove(g, Some(script), old.markers.into_iter());
        }
    }
}

/// The player's vehicle.
pub struct Drive {
    pub me: Vec3,
    /// Its heading, radians, and speed, m/s.
    pub facing: f32,
    pub speed: f32,
    /// Where the player looks from.
    pub eye: Vec3,
}

/// Takes markers away, unless they went with their script.
fn remove(g: &Game<'_>, owner: Option<Script<'_>>, markers: impl Iterator<Item = i32>) {
    if let Some(s) = owner {
        for m in markers {
            s.run_as(|| natives::remove_marker(g, m));
        }
    }
}

/// One look at the route: `hud` the directions above the gauge, `world` the arrows and the pin.
/// Before the gauge's own step.
pub fn step(g: &Game<'_>, s: &mut State, gauge: &mut crate::gauge::State, hud: bool, world: bool) {
    let now = g.now_ms();
    if now < s.last_ms + EVERY_MS {
        return;
    }
    let seconds = (now - s.last_ms).min(1000) as f32 / 1000.0;
    s.last_ms = now;
    let drive = if (hud || world) && !g.cutscene_showing() { gauge.on_the_road(g) } else { None };
    let found = drive.as_ref().and_then(|d| Some((d, g.gps_route().filter(|r| r.on_map)?)));
    if found.is_some() {
        s.seen_ms = now;
    } else if drive.is_some() && s.told.is_some() && now < s.seen_ms + HOLD_MS {
        return;
    }
    if let Some(d) = &drive {
        s.speed = route::eased(s.speed, d.speed, seconds);
    }
    let Some((drive, found)) = found else {
        speedo::directions(None);
        s.clear(g);
        s.guide.clear();
        if s.told.take().is_some() {
            zrox::log!("route: none");
        }
        return;
    };
    let (slot, color, near) = (found.slot, found.color, found.player_at);
    let points = found.points.len();
    let Some(r) = Route::new(found.points) else {
        speedo::directions(None);
        s.clear(g);
        return;
    };
    let (left, off) = r.place(drive.me, near);
    let rgb = s.rgb(g, color);
    if s.told != Some((slot, color)) {
        s.told = Some((slot, color));
        zrox::log!(
            "route: slot {slot}, colour {color:#010X} = {rgb:06X}, {points} points, {:.0} m, player at {near:?}, {left:.0} m left, {off:.1} m off it",
            r.length()
        );
    }
    let next = s.guide.next_with(&r, left, &|at| natives::point_on_road(g, at), &|at| natives::road_way(g, at)).cloned();
    for b in s.guide.news() {
        zrox::log!(
            "route: a road beside it at {:.0}, {:.0} ({}): {}; traffic on its own {:?}, on that {:?}, {:.0} to {:.0} m off, gone at {}",
            b.at.x,
            b.at.y,
            if b.side > 0.0 { "left" } else { "right" },
            if b.half { "the other half of the same road" } else { "an exit" },
            b.own,
            b.other,
            b.away[0],
            b.away[1],
            b.gone
        );
    }
    let turn = next.as_ref().map(|n| n.corner.turn());
    speedo::directions(hud.then(|| Directions { color: rgb, left, turn: turn.map(|t| (t.degrees, (left - t.left).max(0.0))) }));

    if !world || off > OFF_ROUTE {
        s.clear(g);
        return;
    }
    // x3GPS lays the game's arrows along the way to the player's own mark: they are the arrows
    // there, and the pin is ours (2026-12-22). Two rows of them would fight for the game's few.
    let theirs = slot == 0 && speedo::arrows_elsewhere();
    if theirs != s.theirs {
        s.theirs = theirs;
        zrox::log!("route: the arrows on the road are {}", if theirs { "x3GPS's here" } else { "DriveHUD's" });
    }
    if theirs {
        s.clear_rows(g);
    } else {
        s.signs(g, now, &r, left, drive, color, next.as_ref());
    }
    // The player's own mark on the map may lie off the road the route ends on.
    let end = r.at(0.0);
    let goal = match g.waypoint() {
        Some((x, y)) if slot == 0 && Vec3::new(x, y, end.z).distance(end) < 150.0 => Vec3::new(x, y, end.z),
        _ => end,
    };
    s.pin(g, now, goal, drive.me, color);
}
