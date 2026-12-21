//! The GPS route's strip above the gauge (2026-12-18, the Route in HUD row): an arrow the way of
//! the next turn in the route's own colour on the map, how far it is, and how far is left to the
//! goal. On the gauge's glass; in the Windshield style without a plate.

use super::styles::{glow_text, GLOW};
use super::*;

/// What the strip says (the trainer's reading off the shared page, rounded as shown).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Directions {
    /// The route's colour, 0xRRGGBB.
    pub color: u32,
    /// How far is left.
    pub left: String,
    /// The next turn, degrees (left positive: 45, 90, 135, 180 either way), and how far it is.
    pub turn: Option<(i32, String)>,
}

/// The strip's height and the gap under it (at 1440p).
const TALL: f32 = 46.0;
pub const ROOM: f32 = TALL + PANEL_GAP;

/// `m` metres as the strip says them: metres and kilometres, or with `mph` feet and miles.
pub fn distance_text(m: u32, mph: bool) -> String {
    let (small, unit, big, big_unit) = if mph { (m as f32 * 3.28084, "ft", m as f32 / 1609.344, "mi") } else { (m as f32, "m", m as f32 / 1000.0, "km") };
    // Steps the eye can follow: 10 near, 50 farther off.
    let step = if small < 300.0 { 10.0 } else { 50.0 };
    let stepped = (small / step).round() * step;
    if stepped < 1000.0 {
        format!("{stepped:.0} {unit}")
    } else if big < 9.95 {
        format!("{big:.1} {big_unit}")
    } else {
        format!("{big:.0} {big_unit}")
    }
}

/// The strip, `w` wide.
pub(super) fn strip(d: &Directions, w: u32, k: f32, windshield: bool, on: &mut Sheet) -> Option<Layer> {
    let h = (TALL * k).round() as u32;
    let (mut l, mut pen) = (on.layer(w, h), Pen);
    let (wf, hf) = (w as f32, h as f32);
    let mid = hf / 2.0;
    if !windshield {
        l.plate((0.0, 0.0, wf, hf), k, 0.0);
    }
    let c = rgb((d.color >> 16) as u8, (d.color >> 8) as u8, d.color as u8);
    let (big, small) = (Face::ui(21.0 * k, true), Face::ui(14.0 * k, true));
    let icon_at = |x: f32| (x + 17.0 * k, mid);
    let (first, second) = match &d.turn {
        Some((_, far)) => (far.as_str(), Some(d.left.as_str())),
        None => (d.left.as_str(), None),
    };
    if windshield {
        // In the middle, over the speed.
        let tw = pen.size(first, big).0 as f32;
        let x = (wf - tw) / 2.0 - 20.0 * k;
        mark(&mut l, k, icon_at(x - 17.0 * k), 30.0 * k, d.turn.as_ref().map(|t| t.0), c);
        glow_text(&mut l, &mut pen, k, first, big, x + 22.0 * k, mid, 0.0, GLOW);
        if let Some(left) = second {
            glow_text(&mut l, &mut pen, k, left, small, x + tw + 38.0 * k, mid + 2.0 * k, 0.0, GLOW);
        }
        l.bare();
        return Some(l);
    }
    mark(&mut l, k, icon_at(12.0 * k), 30.0 * k, d.turn.as_ref().map(|t| t.0), c);
    pen.text(&mut l, first, big, 56.0 * k, mid, 0.0, INK, 1.0);
    if let Some(left) = second {
        let tw = pen.text(&mut l, left, small, wf - 15.0 * k, mid, 1.0, INK_SOFT, 1.0);
        mark(&mut l, k, (wf - 15.0 * k - tw - 13.0 * k, mid), 14.0 * k, None, c);
    }
    Some(l)
}

/// The turn's arrow, or the goal's flag, `s` tall round `at`.
fn mark(l: &mut Layer, k: f32, (cx, cy): (f32, f32), s: f32, turn: Option<i32>, c: Col) {
    let r = s / 2.0;
    let p = |x: f32, y: f32| (cx + x * r, cy + y * r);
    let w = s * 0.17;
    // Dark under the colour, so that it reads on the day's light glass too.
    for (c, more, alpha) in [(DARK, 2.4 * k, 0.55), (c, 0.0, 1.0)] {
        let Some(deg) = turn else {
            l.line(p(-0.5, -0.85), p(-0.5, 0.9), w * 0.8 + more, c, alpha);
            let g = more / r / 2.0;
            l.poly(&[p(-0.5 - g, -0.9 - g), p(0.85 + 1.6 * g, -0.42), p(-0.5 - g, 0.06 + g)], c, alpha);
            continue;
        };
        // Drawn for a left turn; a right one is its mirror image.
        let m = if deg < 0 { -1.0 } else { 1.0 };
        let q = |x: f32, y: f32| p(x * m, y);
        let head = |l: &mut Layer, tip: (f32, f32), way: (f32, f32)| {
            let (len, half) = (0.62 + more / r * 0.8, 0.46 + more / r * 0.6);
            let side = (-way.1, way.0);
            let (tx, ty) = (tip.0 + way.0 * more / r * 0.5, tip.1 + way.1 * more / r * 0.5);
            let (bx, by) = (tx - way.0 * len, ty - way.1 * len);
            l.poly(&[q(tx, ty), q(bx + side.0 * half, by + side.1 * half), q(bx - side.0 * half, by - side.1 * half)], c, alpha);
        };
        if deg.abs() >= 180 {
            l.line(q(0.5, 0.95), q(0.5, -0.4), w + more, c, alpha);
            let arc = q(0.0, -0.4);
            l.arc(arc, 0.5 * r, w + more, 180.0, 180.0, alpha, |_| c);
            l.line(q(-0.5, -0.4), q(-0.5, 0.3), w + more, c, alpha);
            head(l, (-0.5, 0.8), (0.0, 1.0));
            continue;
        }
        let a = (deg.abs() as f32).to_radians();
        let way = (-a.sin(), -a.cos());
        let (stem, bend, tip) = match deg.abs() {
            0 => (0.0, 0.0, 0.95),
            45 => (0.3, 0.1, 1.35),
            90 => (0.5, -0.2, 1.45),
            _ => (0.5, -0.55, 1.4),
        };
        let end = (stem + way.0 * tip, bend + way.1 * tip);
        let neck = (end.0 - way.0 * 0.5, end.1 - way.1 * 0.5);
        l.line(q(stem, 0.95), q(stem, bend), w + more, c, alpha);
        l.line(q(stem, bend), q(neck.0, neck.1), w + more, c, alpha);
        head(l, end, way);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_read_well() {
        let m = |v| distance_text(v, false);
        assert_eq!((m(0), m(43), m(287), m(312), m(770)), ("0 m".into(), "40 m".into(), "290 m".into(), "300 m".into(), "750 m".into()));
        assert_eq!((m(980), m(1249), m(9_940), m(12_600)), ("1.0 km".into(), "1.2 km".into(), "9.9 km".into(), "13 km".into()));
        let ft = |v| distance_text(v, true);
        assert_eq!((ft(30), ft(200), ft(1609)), ("100 ft".into(), "650 ft".into(), "1.0 mi".into()));
    }

    #[test]
    fn every_turn_draws_on_its_own_side() {
        for windshield in [false, true] {
            for deg in [45, 90, 135, 180] {
                let lit = |turn: i32| {
                    let d = Directions { color: 0xFF_00FF, left: String::new(), turn: Some((turn, String::new())) };
                    let l = Sheet::drawn(|s| strip(&d, 300, 1.0, windshield, s)).expect("drawn");
                    // The middle of the colour drawn.
                    let (mut sum, mut n) = (0.0, 0.0);
                    for (i, p) in l.px.iter().enumerate() {
                        if p[3] > 0.5 && p[0] > 0.8 && p[1] < 0.2 {
                            sum += (i % 300) as f32;
                            n += 1.0;
                        }
                    }
                    assert!(n > 60.0, "{turn}: {n} pixels");
                    sum / n
                };
                let (left, right) = (lit(deg), lit(-deg));
                assert!((left - right).abs() < 20.0, "in the same box");
            }
        }
    }
}
