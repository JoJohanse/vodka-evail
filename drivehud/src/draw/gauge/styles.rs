//! The gauge's other styles (2026-12-18, the Style row): Minimal, a small plate with the numbers
//! and the lamps that are on; Dashboard, a car's two dials side by side, a motorcycle's rev
//! counter and an aircraft's instruments; Windshield, numbers on the screen without a plate, with
//! a horizon and a pitch ladder in aircraft. Sizes are at 1440p, times `k`, as in `gauge.rs`.

use super::*;

/// The trainer's bits of the vehicle functions ([`Gauge::functions`]) and their icons, in the
/// order the lamps stand.
const LAMPS: [(&str, u32); 6] = [("highbeam", 1), ("hazard", 2), ("lock", 32), ("trunk", 8), ("hood", 16), ("windows", 4)];
const HAZARD: u32 = 2;
const GREEN: Col = rgb(96, 226, 138);
const NEEDLE: Col = rgb(255, 92, 70);
const SKY: Col = rgb(62, 132, 214);
const GROUND: Col = rgb(138, 96, 58);
/// The Windshield style's light.
pub(super) const GLOW: Col = rgb(206, 255, 224);

/// The gauge for `g` in its style; `None` where the style has none of its own for the vehicle
/// (the standard gauge is drawn).
pub(super) fn draw(g: &Gauge, k: f32, on: &mut Sheet) -> Option<Layer> {
    let (family, tag, a, b) = style(g.kind);
    match (g.style, family) {
        (MINIMAL, _) => minimal(g, k, family, b, on),
        (DASHBOARD, Family::Car) if revs_known(g) => dashboard(g, k, tag, a, b, on),
        (DASHBOARD, Family::Motorcycle) if revs_known(g) => rev_counter(g, k, tag, a, b, on),
        (DASHBOARD, Family::Aircraft) => instruments(g, k, tag, a, b, on),
        (WINDSHIELD, Family::Aircraft) => pilot_view(g, k, on),
        (WINDSHIELD, _) => windshield(g, k, family, on),
        _ => None,
    }
}

fn blank(w: f32, h: f32, k: f32, on: &mut Sheet) -> (Layer, Pen) {
    (on.layer((w * k).round() as u32, (h * k).round() as u32), Pen)
}

/// A plate with the vehicle's name on the left of its header and its kind on the right.
fn plated(g: &Gauge, w: f32, h: f32, k: f32, tag: &str, a: Col, on: &mut Sheet) -> (Layer, Pen) {
    let (mut l, mut pen) = blank(w, h, k, on);
    let (wf, hf) = (l.w as f32, l.h as f32);
    l.plate((0.0, 0.0, wf, hf), k, 0.0);
    let face = Face::ui(12.0 * k, true);
    let tag_w = pen.text(&mut l, tag, face, wf - 15.0 * k, 18.0 * k, 1.0, deep(a), 1.0);
    let face = Face::ui(15.0 * k, true);
    let name = pen.fitted(&g.name.to_uppercase(), face, (wf - 42.0 * k - tag_w).max(20.0 * k));
    pen.text(&mut l, &name, face, 15.0 * k, 18.0 * k, 0.0, INK, 1.0);
    (l, pen)
}

fn knots(g: &Gauge) -> u32 {
    (g.kmh as f32 / 1.852).round() as u32
}

/// The speed as the vehicle's kind shows it, and its unit.
fn main_speed(g: &Gauge, family: Family) -> (u32, &'static str) {
    match family {
        Family::Boat | Family::Aircraft => (knots(g), "kn"),
        _ => (in_unit(g, g.kmh), unit(g)),
    }
}

fn height(g: &Gauge) -> i32 {
    g.height_m.unwrap_or(g.altitude_m).max(0)
}

/// The icons of the functions that are on; the hazard lights' blinks.
fn lit_lamps(g: &Gauge) -> Vec<&'static str> {
    LAMPS.iter().filter(|&&(_, bit)| g.functions & bit != 0 && (bit != HAZARD || g.blink)).map(|&(name, _)| name).collect()
}

// ---- Minimal --------------------------------------------------------------------------------

fn minimal(g: &Gauge, k: f32, family: Family, b: Col, on: &mut Sheet) -> Option<Layer> {
    let (mut l, mut pen) = blank(248.0, 72.0, k, on);
    let (wf, hf) = (l.w as f32, l.h as f32);
    l.plate((0.0, 0.0, wf, hf), k, 0.0);
    let mid = hf / 2.0;
    let (speed, unit_name) = main_speed(g, family);
    let nw = pen.text(&mut l, &speed.to_string(), Face::ui(42.0 * k, true), 18.0 * k, mid, 0.0, INK, 1.0);
    let uw = pen.text(&mut l, unit_name, Face::ui(13.0 * k, true), 25.0 * k + nw, mid + 9.0 * k, 0.0, INK_SOFT, 1.0);
    let mut right = wf - 16.0 * k;
    match family {
        Family::Car | Family::Motorcycle => {
            gear_box(&mut l, &mut pen, g, k, (right - 18.0 * k, mid), (36.0 * k, 34.0 * k), b);
            right -= 44.0 * k;
        }
        Family::Boat | Family::Aircraft => {
            let (value, what) = if family == Family::Boat { (in_unit(g, g.kmh).to_string(), unit(g)) } else { (height(g).to_string(), "m") };
            let uw = pen.text(&mut l, what, Face::ui(12.0 * k, true), right, mid + 5.0 * k, 1.0, INK_SOFT, 1.0);
            let vw = pen.text(&mut l, &value, Face::ui(25.0 * k, true), right - uw - 5.0 * k, mid, 1.0, INK, 1.0);
            right -= uw + vw + 14.0 * k;
        }
        Family::Bicycle => {}
    }
    // As many of the lamps as fit between the two, from the right.
    let (s, left) = (20.0 * k, 34.0 * k + nw + uw);
    for name in lit_lamps(g) {
        if right - s < left {
            break;
        }
        icon(&mut l, name, (right - s / 2.0, mid), s, lit(name));
        right -= s + 7.0 * k;
    }
    Some(l)
}

// ---- Dashboard ------------------------------------------------------------------------------

/// A round dial: 270 degrees from the lower left, its marks every `step` up to `max`.
struct Dial {
    at: (f32, f32),
    r: f32,
    value: f32,
    max: f32,
    step: f32,
    /// What the numbers are divided by (1000 on a rev counter).
    div: f32,
    /// Where its red zone begins.
    red: Option<f32>,
}

const FROM: f32 = 135.0;
const SPAN: f32 = 270.0;

fn dial(l: &mut Layer, pen: &mut Pen, k: f32, d: &Dial, a: Col, b: Col) {
    let ((cx, cy), r) = (d.at, d.r);
    let frac = (d.value / d.max).clamp(0.0, 1.0);
    let track = r - 6.0 * k;
    // The face in the map's land colour, its rim, the red zone and the fill along the rim.
    l.ring((cx, cy), r / 2.0, r, 0.0, 360.0, 1.0);
    l.arc((cx, cy), r, 1.8 * k, 90.0, 360.0, 0.4, |_| INK);
    if let Some(red) = d.red {
        let f = (red / d.max).clamp(0.0, 1.0);
        l.arc((cx, cy), track, 5.0 * k, FROM + SPAN * f, SPAN * (1.0 - f), 0.85, |_| RED);
    }
    l.arc((cx, cy), track, 5.0 * k, FROM, SPAN * frac, 1.0, |t| {
        if d.red.is_some_and(|red| t * frac * d.max >= red) { RED } else { mix(a, b, t * frac) }
    });
    let face = Face::ui(12.0 * k, true);
    for i in 0..=(d.max / d.step).round() as i32 * 2 {
        let v = i as f32 * d.step / 2.0;
        let (s, c) = (FROM + SPAN * v / d.max).to_radians().sin_cos();
        let major = i % 2 == 0;
        let red = d.red.is_some_and(|red| v >= red);
        let (outer, len) = (track - 5.0 * k, if major { 9.0 } else { 5.0 } * k);
        let col = if red { deep(RED) } else { INK };
        l.line((cx + c * outer, cy + s * outer), (cx + c * (outer - len), cy + s * (outer - len)), if major { 2.2 } else { 1.3 } * k, col, if major { 0.85 } else { 0.45 });
        if major {
            let lr = track - 25.0 * k;
            pen.text(l, &format!("{}", (v / d.div) as u32), face, cx + c * lr, cy + s * lr, 0.5, if red { deep(RED) } else { INK_SOFT }, 1.0);
        }
    }
}

fn needle(l: &mut Layer, k: f32, d: &Dial) {
    let (cx, cy) = d.at;
    let (s, c) = (FROM + SPAN * (d.value / d.max).clamp(0.0, 1.0)).to_radians().sin_cos();
    let tip = d.r - 13.0 * k;
    let (tail, half) = (15.0 * k, 2.6 * k);
    l.poly(&[(cx - c * tail - s * half, cy - s * tail + c * half), (cx + c * tip, cy + s * tip), (cx - c * tail + s * half, cy - s * tail - c * half)], NEEDLE, 1.0);
    l.circle((cx, cy), 8.5 * k, DARK, 1.0);
    l.circle((cx, cy), 3.2 * k, PAPER, 1.0);
}

/// The rev counter's dial for `g` at `at`.
fn rev_dial(g: &Gauge, at: (f32, f32), r: f32) -> Dial {
    let redline = g.redline as f32;
    let max = (redline * 1.12 / 1000.0).ceil() * 1000.0;
    let step = if max > 10_000.0 { 2000.0 } else { 1000.0 };
    Dial { at, r, value: g.rpm.unwrap_or(0) as f32, max: (max / step).ceil() * step, step, div: 1000.0, red: Some(redline) }
}

/// The light that says it is time to shift: red from a tenth under the redline. The redline is the
/// engine's rev limit since v2.0 (6400 in a Dubsta, whose gearbox shifts at 5952 at full throttle):
/// the light comes on just before the gearbox shifts when driving hard.
fn shift_light(l: &mut Layer, g: &Gauge, at: (f32, f32), k: f32) {
    let on = g.rpm.unwrap_or(0) as f32 >= g.redline as f32 * 0.9;
    if on {
        l.circle(at, 8.5 * k, RED, 0.35);
    }
    l.circle(at, 4.8 * k, if on { RED } else { INK }, if on { 1.0 } else { 0.16 });
}

/// Whether the vehicle has any of the small meters; a strip under the dials then holds them.
fn metered(g: &Gauge) -> bool {
    g.fuel.is_some() || g.engine.is_some() || g.nitrous.is_some()
}

/// The strip's height, and its middle from the plate's lower edge.
const STRIP: f32 = 30.0;
const STRIP_MID: f32 = 22.0;
/// The nitrous's colour, and its light while it is on.
const NITROUS: Col = rgb(84, 168, 255);
const BOOST: Col = rgb(168, 232, 255);

/// A small meter from `x0` to `x1`: its icon, then slanted segments filled to `percent` in `c`.
fn meter(l: &mut Layer, k: f32, name: &str, (x0, x1): (f32, f32), y: f32, percent: u8, icon_c: Col, c: Col) {
    let s = 19.0 * k;
    icon(l, name, (x0 + s / 2.0, y), s, icon_c);
    let (from, half, skew, gap) = (x0 + s + 9.0 * k, 4.5 * k, 3.0 * k, 2.5 * k);
    let n = (((x1 - from) / (11.0 * k)).round() as i32).max(4);
    let sw = (x1 - from - skew - gap * (n - 1) as f32) / n as f32;
    let lit = f32::from(percent.min(100)) / 100.0 * n as f32;
    for i in 0..n {
        let x = from + i as f32 * (sw + gap);
        let pts = [(x + skew, y - half), (x + sw + skew, y - half), (x + sw, y + half), (x, y + half)];
        let on = (lit - i as f32).clamp(0.0, 1.0);
        if on < 1.0 {
            l.poly(&pts, INK, 0.14 * (1.0 - on));
        }
        if on > 0.0 {
            l.poly(&pts, c, 0.95 * on);
        }
    }
}

/// The petrol, the nitrous and the engine in their places (`None`: no room for it) at the height
/// `y`. Light while all is well, amber when it runs low, red when it is nearly gone.
fn meters(l: &mut Layer, g: &Gauge, k: f32, y: f32, fuel: (f32, f32), nitrous: (f32, f32), engine: (f32, f32)) {
    let state = |v: u8, amber: u8, red: u8| if v <= red { RED } else if v <= amber { AMBER } else { INK };
    if let Some(v) = g.fuel {
        let c = state(v, 25, 10);
        meter(l, k, "fuel", fuel, y, v, c, c);
    }
    if let Some(v) = g.nitrous {
        let c = if g.boosting { BOOST } else { NITROUS };
        if g.boosting {
            l.circle((nitrous.0 + 9.5 * k, y), 15.0 * k, NITROUS, 0.4);
        }
        meter(l, k, "nitrous", nitrous, y, v, if v == 0 { INK_SOFT } else { c }, c);
    }
    if let Some(v) = g.engine {
        // It smokes from 40 % down and burns at none.
        let c = state(v, 60, 35);
        meter(l, k, "motor", engine, y, v, c, c);
    }
}

fn dashboard(g: &Gauge, k: f32, tag: &str, a: Col, b: Col, on: &mut Sheet) -> Option<Layer> {
    let (mut l, mut pen) = plated(g, 520.0, if metered(g) { 238.0 + STRIP } else { 238.0 }, k, tag, a, on);
    let mid = l.w as f32 / 2.0;
    let r = 92.0 * k;
    let (speed, top) = (in_unit(g, g.kmh), in_unit(g, g.top_kmh));
    let (max, step) = scale_of(top, unit_f(g, 240.0), unit_f(g, 60.0));
    let left = Dial { at: (112.0 * k, 135.0 * k), r, value: speed as f32, max, step, div: 1.0, red: None };
    let right = rev_dial(g, (l.w as f32 - 112.0 * k, 135.0 * k), r);
    dial(&mut l, &mut pen, k, &left, a, b);
    dial(&mut l, &mut pen, k, &right, a, b);
    let (lx, ly) = left.at;
    pen.text(&mut l, &speed.to_string(), Face::ui(30.0 * k, true), lx, ly + 43.0 * k, 0.5, INK, 1.0);
    pen.text(&mut l, unit(g), Face::ui(12.0 * k, true), lx, ly + 66.0 * k, 0.5, INK_SOFT, 1.0);
    let (rx, ry) = right.at;
    pen.text(&mut l, "x1000", Face::ui(12.0 * k, true), rx, ry + 47.0 * k, 0.5, INK_SOFT, 1.0);
    pen.text(&mut l, "rpm", Face::ui(12.0 * k, true), rx, ry + 63.0 * k, 0.5, INK_SOFT, 1.0);
    needle(&mut l, k, &left);
    needle(&mut l, k, &right);
    shift_light(&mut l, g, (rx, ry - 38.0 * k), k);
    // Between the dials: the indicators, the gear and the lamps.
    arrows(&mut l, g, k, (mid, 62.0 * k), 33.0 * k);
    gear_badge(&mut l, &mut pen, g, k, (mid, 114.0 * k), (58.0 * k, 56.0 * k), b);
    for (i, (name, bit)) in LAMPS.iter().enumerate() {
        let at = (mid + (i % 3) as f32 * 30.0 * k - 30.0 * k, (171.0 + (i / 3) as f32 * 31.0) * k);
        lamp(&mut l, g, name, *bit, at, 22.0 * k);
    }
    // Under each dial its own: the petrol, the engine; the nitrous between them.
    let (w, y) = (l.w as f32, l.h as f32 - STRIP_MID * k);
    meters(&mut l, g, k, y, (24.0 * k, 196.0 * k), (mid - 48.0 * k, mid + 48.0 * k), (w - 196.0 * k, w - 24.0 * k));
    Some(l)
}

/// Both indicators `off` from `x`, green while the hazard lights blink.
fn arrows(l: &mut Layer, g: &Gauge, k: f32, (x, y): (f32, f32), off: f32) {
    let on = g.functions & HAZARD != 0 && g.blink;
    for (name, d) in [("left", -1.0), ("right", 1.0)] {
        let p = |dx: f32, dy: f32| (x + d * (off + dx * k), y + dy * k);
        let (c, al) = if on { (GREEN, 1.0) } else { (INK, 0.16) };
        let _ = name;
        l.poly(&[p(13.0, 0.0), p(1.0, -10.5), p(1.0, 10.5)], c, al);
        l.poly(&[p(1.0, -4.5), p(-10.0, -4.5), p(-10.0, 4.5), p(1.0, 4.5)], c, al);
    }
}

/// A warning lamp: its icon in its colour while on, a shadow of it while off.
fn lamp(l: &mut Layer, g: &Gauge, name: &str, bit: u32, at: (f32, f32), s: f32) {
    if g.functions & bit != 0 && (bit != HAZARD || g.blink) {
        icon(l, name, at, s, lit(name));
        return;
    }
    // Faint ink: drawn on its own and laid in thin, as the icons are drawn solid.
    let area = (((at.0 - s) as i32).max(0), ((at.1 - s) as i32).max(0), ((at.0 + s) as i32).min(l.w), ((at.1 + s) as i32).min(l.h));
    if area.0 >= area.2 || area.1 >= area.3 {
        return;
    }
    let mark = layer::mark_of(20 + u64::from(bit), &[at.0, at.1, s]);
    let mut faint = None;
    l.tiles(area, mark, |_, _| Some(0), |l, (x0, y0, x1, y1)| {
        let faint = faint.get_or_insert_with(|| {
            let mut f = Layer::piece((area.0, area.1), (area.2 - area.0, area.3 - area.1));
            icon(&mut f, name, at, s, INK);
            f
        });
        for y in y0..y1 {
            for x in x0..x1 {
                l.put(x, y, INK, faint.alpha(x, y) * 0.2);
            }
        }
    });
}

/// The gear in a large badge.
fn gear_badge(l: &mut Layer, pen: &mut Pen, g: &Gauge, k: f32, at: (f32, f32), size: (f32, f32), b: Col) {
    let (text, reverse) = gear_text(g);
    badge(l, at, size, k, if reverse { RED } else { b });
    pen.text(l, &text, Face::ui(if text.len() > 1 { 19.0 } else { 36.0 } * k, true), at.0, at.1, 0.5, DARK, if text == "OFF" { 0.6 } else { 1.0 });
}

/// A motorcycle's dashboard: one large rev counter with the speed in it.
fn rev_counter(g: &Gauge, k: f32, tag: &str, a: Col, b: Col, on: &mut Sheet) -> Option<Layer> {
    let (mut l, mut pen) = plated(g, 300.0, if metered(g) { 262.0 + STRIP } else { 262.0 }, k, tag, a, on);
    let mid = l.w as f32 / 2.0;
    let d = rev_dial(g, (mid, 146.0 * k), 106.0 * k);
    dial(&mut l, &mut pen, k, &d, a, b);
    let (s, c) = (FROM + SPAN * (d.value / d.max).clamp(0.0, 1.0)).to_radians().sin_cos();
    let at = (mid + c * (d.r - 6.0 * k), d.at.1 + s * (d.r - 6.0 * k));
    l.circle(at, 7.5 * k, DARK, 0.92);
    l.circle(at, 5.2 * k, PAPER, 1.0);
    pen.text(&mut l, &in_unit(g, g.kmh).to_string(), Face::ui(56.0 * k, true), mid, 138.0 * k, 0.5, INK, 1.0);
    pen.text(&mut l, unit(g), Face::ui(14.0 * k, true), mid, 175.0 * k, 0.5, INK_SOFT, 1.0);
    gear_badge(&mut l, &mut pen, g, k, (mid, 218.0 * k), (46.0 * k, 44.0 * k), b);
    shift_light(&mut l, g, (mid, 96.0 * k), k);
    let right = l.w as f32 - 26.0 * k;
    lamp(&mut l, g, "highbeam", 1, (26.0 * k, 238.0 * k), 22.0 * k);
    lamp(&mut l, g, "hazard", HAZARD, (right, 238.0 * k), 22.0 * k);
    let (w, y) = (l.w as f32, l.h as f32 - STRIP_MID * k);
    if g.nitrous.is_some() {
        meters(&mut l, g, k, y, (16.0 * k, 98.0 * k), (109.0 * k, 191.0 * k), (w - 98.0 * k, w - 16.0 * k));
    } else {
        meters(&mut l, g, k, y, (18.0 * k, 142.0 * k), (0.0, 0.0), (w - 142.0 * k, w - 18.0 * k));
    }
    Some(l)
}

// ---- Aircraft -------------------------------------------------------------------------------

/// Where the world is, seen from the cockpit: the way to the sky and along the horizon on the
/// picture (y down). Banked right, the horizon's right end goes up.
fn horizon(g: &Gauge) -> (f32, (f32, f32), (f32, f32)) {
    let (s, c) = f32::from(g.roll.unwrap_or(0)).to_radians().sin_cos();
    (f32::from(g.pitch.unwrap_or(0)), (-s, -c), (c, -s))
}

/// The attitude indicator: sky and ground with a pitch ladder, `half` to each side.
fn attitude(l: &mut Layer, pen: &mut Pen, g: &Gauge, k: f32, (cx, cy): (f32, f32), half: f32) {
    let (pitch, sky, along) = horizon(g);
    let per_deg = half / 24.0;
    let r = (cx - half, cy - half, cx + half, cy + half);
    let round = 16.0 * k;
    let inside = |fx: f32, fy: f32| {
        let (qx, qy) = ((fx - cx).abs() - half + round, (fy - cy).abs() - half + round);
        cover((qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - round)
    };
    let mark = layer::mark_of(50, &[cx, cy, half, k, pitch, sky.0, sky.1]);
    l.each(r, mark, |fx, fy| {
        let up = (fx - cx) * sky.0 + (fy - cy) * sky.1 + pitch * per_deg;
        let ground = cover(up);
        let depth = (up.abs() / (2.0 * half)).min(1.0);
        let c = inside(fx, fy);
        (c > 0.0).then(|| (mix(mix(SKY, rgb(30, 78, 150), depth), mix(GROUND, rgb(84, 56, 34), depth), ground), 0.93 * c))
    });
    let place = |deg: f32, side: f32| {
        let d = (deg - pitch) * per_deg;
        (cx + sky.0 * d + along.0 * side, cy + sky.1 * d + along.1 * side)
    };
    let seen = |(x, y): (f32, f32)| ((half - (x - cx).abs().max((y - cy).abs())) / (14.0 * k)).clamp(0.0, 1.0);
    // The horizon, across.
    l.each(r, mark ^ 1, |fx, fy| {
        let up = (fx - cx) * sky.0 + (fy - cy) * sky.1 + pitch * per_deg;
        let c = cover(up.abs() - 0.9 * k) * inside(fx, fy);
        (c > 0.0).then_some((PAPER, c))
    });
    let face = Face::ui(10.5 * k, true);
    for i in -18i32..=18 {
        let deg = i as f32 * 5.0;
        let alpha = seen(place(deg, 0.0));
        if i == 0 || alpha <= 0.0 {
            continue;
        }
        let long = i % 2 == 0;
        let reach = if long { 24.0 } else { 12.0 } * k;
        l.line(place(deg, -reach), place(deg, reach), 1.5 * k, PAPER, 0.85 * alpha);
        if long {
            let (x, y) = place(deg, reach + 11.0 * k);
            pen.text(l, &(i * 5).abs().to_string(), face, x, y, 0.5, PAPER, 0.85 * alpha.min(seen((x, y))));
        }
    }
    // The aircraft: two wings and a dot.
    for d in [-1.0, 1.0] {
        l.line((cx + d * 18.0 * k, cy), (cx + d * 46.0 * k, cy), 6.0 * k, DARK, 0.8);
        l.line((cx + d * 18.0 * k, cy), (cx + d * 46.0 * k, cy), 3.2 * k, AMBER, 1.0);
    }
    l.circle((cx, cy), 4.4 * k, DARK, 0.8);
    l.circle((cx, cy), 2.8 * k, AMBER, 1.0);
    l.keep_light(r);
}

/// A tape that rolls past its value: marks every `step`, a number on every `label`th unit.
#[allow(clippy::too_many_arguments)]
fn tape(l: &mut Layer, pen: &mut Pen, k: f32, (x0, y0, x1, y1): (f32, f32, f32, f32), value: i32, per: f32, step: i32, label: i32, marks_right: bool) {
    let mid = (y0 + y1) / 2.0;
    l.each_glass((x0 as i32, y0 as i32, x1 as i32, y1 as i32), layer::mark_of(51, &[x0, y0, x1, y1]), |_, _| Some(0), |_, _, g| g[1] = 1.0);
    let half = (y1 - y0) / 2.0;
    let reach = (half / (per * k)).ceil() as i32;
    let face = Face::ui(12.0 * k, true);
    let first = (value - reach).div_euclid(step);
    for i in first..=(value + reach).div_euclid(step) + 1 {
        let v = i * step;
        let y = mid - (v - value) as f32 * per * k;
        let alpha = ((half - (y - mid).abs()) / (16.0 * k)).clamp(0.0, 1.0);
        if v < 0 || alpha <= 0.0 {
            continue;
        }
        let major = v % label == 0;
        let len = if major { 10.0 } else { 6.0 } * k;
        let (from, to) = if marks_right { (x1, x1 - len) } else { (x0, x0 + len) };
        l.line((from, y), (to, y), 1.5 * k, INK, if major { 0.8 } else { 0.45 } * alpha);
        // The box in the middle covers the numbers there.
        if major && (y - mid).abs() > 21.0 * k {
            let x = if marks_right { x1 - 15.0 * k } else { x0 + 15.0 * k };
            pen.text(l, &v.to_string(), face, x, y, if marks_right { 1.0 } else { 0.0 }, INK_SOFT, alpha);
        }
    }
    let shown = (x0 - 2.0 * k, mid - 16.0 * k, x1 + 2.0 * k, mid + 16.0 * k);
    l.round_rect(shown, 7.0 * k, None, |_| (DARK, 1.0));
    l.round_rect(shown, 7.0 * k, Some(1.5 * k), |_| (PAPER, 0.75));
    pen.text(l, &value.to_string(), Face::ui(21.0 * k, true), (x0 + x1) / 2.0, mid, 0.5, PAPER, 1.0);
    l.keep_light(shown);
}

fn climb_text(g: &Gauge) -> String {
    let climb = g.climb_dm as f32 / 10.0;
    if climb.abs() < 0.3 { "0.0 m/s".into() } else { format!("{climb:+.1} m/s") }
}

/// An aircraft's dashboard: the horizon between the speed's and the height's tapes, the compass
/// under them.
fn instruments(g: &Gauge, k: f32, tag: &str, a: Col, b: Col, on: &mut Sheet) -> Option<Layer> {
    let (mut l, mut pen) = plated(g, 440.0, 300.0, k, tag, a, on);
    let (w, mid) = (l.w as f32, l.w as f32 / 2.0);
    let (top, bottom) = (58.0 * k, 226.0 * k);
    let label = Face::ui(11.0 * k, true);
    pen.text(&mut l, "KNOTS", label, 57.0 * k, 46.0 * k, 0.5, INK_SOFT, 1.0);
    pen.text(&mut l, "HEIGHT (M)", label, w - 57.0 * k, 46.0 * k, 0.5, INK_SOFT, 1.0);
    attitude(&mut l, &mut pen, g, k, (mid, 130.0 * k), 92.0 * k);
    tape(&mut l, &mut pen, k, (20.0 * k, top, 94.0 * k, bottom), knots(g) as i32, 1.6, 10, 20, true);
    tape(&mut l, &mut pen, k, (w - 94.0 * k, top, w - 20.0 * k, bottom), height(g), 0.8, 20, 40, false);
    let small = Face::ui(13.0 * k, true);
    pen.text(&mut l, &format!("{} {}", in_unit(g, g.kmh), unit(g)), small, 57.0 * k, 243.0 * k, 0.5, INK, 1.0);
    let c = if g.climb_dm > 3 { GREEN } else if g.climb_dm < -3 { AMBER } else { INK };
    pen.text(&mut l, &climb_text(g), small, w - 57.0 * k, 243.0 * k, 0.5, if c == INK { INK } else { deep(c) }, 1.0);
    compass(&mut l, &mut pen, k, (70.0 * k, w - 70.0 * k), 268.0 * k, g.heading as f32, b);
    Some(l)
}

// ---- Windshield -----------------------------------------------------------------------------

/// Light on the screen with a soft shadow, so that it reads on a bright wall and in the dark.
pub(super) fn glow_text(l: &mut Layer, pen: &mut Pen, k: f32, s: &str, face: Face, x: f32, mid: f32, align: f32, c: Col) -> f32 {
    for (dx, dy) in [(-1.6, 0.0), (1.6, 0.0), (0.0, -1.6), (0.0, 1.6), (1.4, 1.8), (-1.2, 1.4)] {
        pen.text(l, s, face, x + dx * k, mid + dy * k, align, DARK, 0.3);
    }
    pen.text(l, s, face, x, mid, align, c, 1.0)
}

fn glow_line(l: &mut Layer, k: f32, a: (f32, f32), b: (f32, f32), w: f32, c: Col, alpha: f32) {
    l.line(a, b, w * k + 2.6 * k, DARK, 0.4 * alpha);
    l.line(a, b, w * k, c, alpha);
}

fn glow_icon(l: &mut Layer, k: f32, name: &str, at: (f32, f32), s: f32, c: Col) {
    for (dx, dy) in [(-1.3, 0.0), (1.3, 0.0), (0.0, 1.5)] {
        icon(l, name, (at.0 + dx * k, at.1 + dy * k), s, DARK);
    }
    icon(l, name, at, s, c);
}

fn windshield(g: &Gauge, k: f32, family: Family, on: &mut Sheet) -> Option<Layer> {
    let (mut l, mut pen) = blank(400.0, 178.0, k, on);
    let mid = l.w as f32 / 2.0;
    let (speed, unit_name) = main_speed(g, family);
    let nw = glow_text(&mut l, &mut pen, k, &speed.to_string(), Face::ui(88.0 * k, true), mid, 56.0 * k, 0.5, GLOW);
    glow_text(&mut l, &mut pen, k, unit_name, Face::ui(17.0 * k, true), mid + nw / 2.0 + 9.0 * k, 80.0 * k, 0.0, GLOW);
    match family {
        Family::Car | Family::Motorcycle => {
            let (text, reverse) = gear_text(g);
            let c = if reverse { deep(RED) } else { GLOW };
            glow_text(&mut l, &mut pen, k, &text, Face::ui(if text.len() > 1 { 22.0 } else { 40.0 } * k, true), 52.0 * k, 58.0 * k, 0.5, c);
        }
        Family::Boat => {
            glow_text(&mut l, &mut pen, k, &format!("{} {}", in_unit(g, g.kmh), unit(g)), Face::ui(18.0 * k, true), 52.0 * k, 60.0 * k, 0.5, GLOW);
        }
        _ => {}
    }
    // A thin shallow arc under the speed: the revs, or the speed where the game gives no revs.
    let (frac, red) = if revs_known(g) {
        let d = rev_dial(g, (0.0, 0.0), 1.0);
        (d.value / d.max, Some(g.redline as f32 / d.max))
    } else {
        let (max, _) = scale_of(g.top_kmh, 120.0, 40.0);
        (g.kmh as f32 / max, None)
    };
    let (frac, r, half) = (frac.clamp(0.0, 1.0), 470.0 * k, 20.0f32);
    let at = (mid, 128.0 * k - r);
    // Angles run clockwise (90 = down), so the arc's left end is its last.
    l.arc(at, r, 8.0 * k, 90.0 - half, 2.0 * half, 0.4, |_| DARK);
    l.arc(at, r, 3.0 * k, 90.0 - half, 2.0 * half, 0.4, |_| GLOW);
    if let Some(red) = red {
        l.arc(at, r, 5.0 * k, 90.0 - half, 2.0 * half * (1.0 - red), 0.9, |_| RED);
    }
    let over = red.is_some_and(|red| frac >= red);
    l.arc(at, r, 5.0 * k, 90.0 + half - 2.0 * half * frac, 2.0 * half * frac, 1.0, |_| if over { RED } else { GLOW });
    let lamps = lit_lamps(g);
    let (s, gap) = (22.0 * k, 12.0 * k);
    let mut x = mid - (lamps.len() as f32 * (s + gap) - gap) / 2.0 + s / 2.0;
    for name in lamps {
        glow_icon(&mut l, k, name, (x, 156.0 * k), s, lit(name));
        x += s + gap;
    }
    // No glass and no ink that turns dark by day: light at every hour.
    l.bare();
    Some(l)
}

/// The Windshield style in aircraft: a pitch ladder round the horizon, the speed on its left, the
/// height and the climb on its right, the heading above.
fn pilot_view(g: &Gauge, k: f32, on: &mut Sheet) -> Option<Layer> {
    let (mut l, mut pen) = blank(560.0, 320.0, k, on);
    let w = l.w as f32;
    let (cx, cy) = (w / 2.0, 182.0 * k);
    compass(&mut l, &mut pen, k, (cx - 130.0 * k, cx + 130.0 * k), 22.0 * k, g.heading as f32, GLOW);
    let (pitch, sky, along) = horizon(g);
    let half = 116.0 * k;
    let per_deg = half / 18.0;
    let place = |deg: f32, side: f32| {
        let d = (deg - pitch) * per_deg;
        (cx + sky.0 * d + along.0 * side, cy + sky.1 * d + along.1 * side)
    };
    let seen = |(x, y): (f32, f32)| ((half - ((x - cx).powi(2) + (y - cy).powi(2)).sqrt()) / (18.0 * k)).clamp(0.0, 1.0);
    let face = Face::ui(12.0 * k, true);
    for i in -18i32..=18 {
        let deg = i as f32 * 5.0;
        let alpha = seen(place(deg, 0.0));
        if alpha <= 0.0 {
            continue;
        }
        let (inner, outer) = if i == 0 { (22.0 * k, 104.0 * k) } else { (26.0 * k, 62.0 * k) };
        for d in [-1.0, 1.0] {
            let (from, to) = (place(deg, d * inner), place(deg, d * outer));
            if i < 0 {
                // Below the horizon the lines are broken, as in an aircraft.
                let at = |t: f32| (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
                for t in [0.0, 0.38, 0.76] {
                    glow_line(&mut l, k, at(t), at(t + 0.24), 1.7, GLOW, alpha);
                }
            } else {
                glow_line(&mut l, k, from, to, if i == 0 { 2.2 } else { 1.7 }, GLOW, alpha);
            }
            if i != 0 && i % 2 == 0 && alpha > 0.5 {
                let (x, y) = place(deg, d * (outer + 13.0 * k));
                glow_text(&mut l, &mut pen, k, &(i * 5).abs().to_string(), face, x, y, 0.5, GLOW);
            }
        }
    }
    // Where the nose points.
    l.circle((cx, cy), 7.5 * k, DARK, 0.35);
    l.arc((cx, cy), 6.0 * k, 2.0 * k, 90.0, 360.0, 1.0, |_| GLOW);
    for d in [-1.0, 1.0] {
        glow_line(&mut l, k, (cx + d * 7.0 * k, cy), (cx + d * 17.0 * k, cy), 2.0, GLOW, 1.0);
    }
    let big = Face::ui(34.0 * k, true);
    let label = Face::ui(13.0 * k, true);
    for (x, value, what) in [(64.0 * k, knots(g).to_string(), "KNOTS"), (w - 64.0 * k, height(g).to_string(), "M")] {
        let frame = (x - 50.0 * k, cy - 24.0 * k, x + 50.0 * k, cy + 24.0 * k);
        l.round_rect(frame, 8.0 * k, None, |_| (DARK, 0.22));
        l.round_rect(frame, 8.0 * k, Some(1.8 * k), |_| (GLOW, 0.9));
        glow_text(&mut l, &mut pen, k, &value, big, x, cy, 0.5, GLOW);
        glow_text(&mut l, &mut pen, k, what, label, x, cy - 37.0 * k, 0.5, GLOW);
    }
    glow_text(&mut l, &mut pen, k, &climb_text(g), label, w - 64.0 * k, cy + 39.0 * k, 0.5, GLOW);
    glow_text(&mut l, &mut pen, k, &format!("{} {}", in_unit(g, g.kmh), unit(g)), label, 64.0 * k, cy + 39.0 * k, 0.5, GLOW);
    // No glass and no ink that turns dark by day: light at every hour.
    l.bare();
    Some(l)
}
