//! The gauge's picture and the shapes drawn on it, kept from one reading to the next
//! (2026-12-20: at 4K, on a processor the title keeps busy, a whole picture for every reading was
//! more than the gauge's thread got done).
//!
//! The picture is cut in tiles. A gauge is drawn twice: first each shape only leaves its mark on
//! the tiles it touches, then the tiles whose marks are others than last time are cleared and all
//! the shapes are drawn again, in those only. A speedometer whose needle moves has most of its
//! picture as it was. What a shape leaves in a tile depends on nothing but its mark and the shapes
//! under it, so this is the picture a whole drawing gives.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::super::canvas::{Canvas, Face};
use super::*;

/// A tile's side in pixels.
const TILE: i32 = 16;
/// How far a tile's pixels lie from its middle at most, with some to spare.
const REACH: f32 = 10.8;

/// One mark out of two, another one whenever either is.
fn stir(a: u64, b: u64) -> u64 {
    let x = (a ^ b).wrapping_add(0x9E37_79B9_7F4A_7C15).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    x ^ (x >> 32)
}

/// The mark of a kind of shape with these sizes and colours.
pub(super) fn mark_of(kind: u64, numbers: &[f32]) -> u64 {
    numbers.iter().fold(stir(0, kind), |m, v| stir(m, u64::from(v.to_bits())))
}

fn mark_of_text(text: &str) -> u64 {
    text.bytes().fold(stir(0, text.len() as u64), |m, b| stir(m, u64::from(b)))
}

pub(super) fn cover(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

/// A picture with premultiplied alpha that shapes are laid over, or a piece of one.
pub(super) struct Layer {
    /// Where it begins in its picture (0, 0 but for a piece).
    from: (i32, i32),
    pub(super) w: i32,
    pub(super) h: i32,
    /// [`Rgba::glass`], 0 to 1.
    pub(super) glass: Vec<[f32; 4]>,
    pub(super) px: Vec<[f32; 4]>,
    /// The shapes only leave their marks now.
    marking: bool,
    /// The tiles in a row, each tile's marks, and whether it is drawn.
    across: i32,
    marks: Vec<u64>,
    stale: Vec<bool>,
}

impl Layer {
    /// An empty one that is drawn on everywhere.
    pub(super) fn new(w: u32, h: u32) -> Layer {
        Layer::piece((0, 0), (w as i32, h as i32))
    }

    /// The piece from `from` on, `w` x `h`: shapes keep the whole picture's places on it.
    pub(super) fn piece(from: (i32, i32), (w, h): (i32, i32)) -> Layer {
        let (across, down) = ((w + TILE - 1) / TILE, (h + TILE - 1) / TILE);
        let (pixels, tiles) = ((w * h) as usize, (across * down) as usize);
        Layer { from, w, h, px: vec![[0.0; 4]; pixels], glass: vec![[0.0; 4]; pixels], marking: false, across, marks: vec![0; tiles], stale: vec![true; tiles] }
    }

    fn index(&self, x: i32, y: i32) -> usize {
        ((y - self.from.1) * self.w + x - self.from.0) as usize
    }

    /// How much of the pixel is covered.
    pub(super) fn alpha(&self, x: i32, y: i32) -> f32 {
        self.px[self.index(x, y)][3]
    }

    /// The tile's pixels, to before the last two.
    fn tile(&self, at: usize) -> (i32, i32, i32, i32) {
        let (x, y) = (at as i32 % self.across * TILE, at as i32 / self.across * TILE);
        (x, y, (x + TILE).min(self.w), (y + TILE).min(self.h))
    }

    /// Has `paint` do the pixels from (x0, y0) to before (x1, y1) tile by tile, where they are to
    /// be drawn, or marks those tiles with `mark`. `seen` says, for a tile's middle, what it sees of
    /// the shape: nothing, or a number that is another one where it looks different there.
    pub(super) fn tiles(
        &mut self,
        (x0, y0, x1, y1): (i32, i32, i32, i32),
        mark: u64,
        seen: impl Fn(f32, f32) -> Option<u64>,
        mut paint: impl FnMut(&mut Layer, (i32, i32, i32, i32)),
    ) {
        let (fx, fy) = self.from;
        let (x0, y0, x1, y1) = (x0.max(fx), y0.max(fy), x1.min(fx + self.w), y1.min(fy + self.h));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for ty in (y0 - fy) / TILE..=(y1 - 1 - fy) / TILE {
            for tx in (x0 - fx) / TILE..=(x1 - 1 - fx) / TILE {
                let at = (ty * self.across + tx) as usize;
                if !self.marking && !self.stale[at] {
                    continue;
                }
                let (left, top) = (fx + tx * TILE, fy + ty * TILE);
                let middle = TILE as f32 / 2.0;
                let Some(there) = seen(left as f32 + middle, top as f32 + middle) else { continue };
                if self.marking {
                    self.marks[at] = stir(stir(self.marks[at], mark), there);
                } else {
                    paint(self, (left.max(x0), top.max(y0), (left + TILE).min(x1), (top + TILE).min(y1)));
                }
            }
        }
    }

    /// The pixels from (x0, y0) to (x1, y1), one margin wider, with their centres, as [`Self::tiles`].
    pub(super) fn each_seen(
        &mut self,
        (x0, y0, x1, y1): (f32, f32, f32, f32),
        mark: u64,
        seen: impl Fn(f32, f32) -> Option<u64>,
        mut f: impl FnMut(f32, f32) -> Option<(Col, f32)>,
    ) {
        let area = ((x0.floor() as i32) - 1, (y0.floor() as i32) - 1, (x1.ceil() as i32) + 1, (y1.ceil() as i32) + 1);
        self.tiles(area, mark, seen, |l, (x0, y0, x1, y1)| {
            for y in y0..y1 {
                for x in x0..x1 {
                    if let Some((c, a)) = f(x as f32 + 0.5, y as f32 + 0.5) {
                        l.put(x, y, c, a);
                    }
                }
            }
        });
    }

    /// [`Self::each_seen`] where every tile there may see the shape.
    pub(super) fn each(&mut self, area: (f32, f32, f32, f32), mark: u64, f: impl FnMut(f32, f32) -> Option<(Col, f32)>) {
        self.each_seen(area, mark, |_, _| Some(0), f);
    }

    /// Lays `c` over a pixel of the picture.
    pub(super) fn put(&mut self, x: i32, y: i32, c: Col, a: f32) {
        self.lay(x, y, c, a, f32::from(u8::from(c == INK || c == INK_SOFT)));
    }

    /// As [`Self::put`], saying how much of the colour is ink.
    fn lay(&mut self, x: i32, y: i32, c: Col, a: f32, ink: f32) {
        if a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let at = self.index(x, y);
        let p = &mut self.px[at];
        for i in 0..3 {
            p[i] = c[i] * a + p[i] * (1.0 - a);
        }
        p[3] = a + p[3] * (1.0 - a);
        let g = &mut self.glass[at];
        g[3] = ink * a + g[3] * (1.0 - a);
    }

    /// Changes the glass of the pixels from (x0, y0) to before (x1, y1): `f` by their centres.
    pub(super) fn each_glass(&mut self, area: (i32, i32, i32, i32), mark: u64, seen: impl Fn(f32, f32) -> Option<u64>, f: impl Fn(f32, f32, &mut [f32; 4])) {
        self.tiles(area, mark, seen, |l, (x0, y0, x1, y1)| {
            for y in y0..y1 {
                for x in x0..x1 {
                    let at = l.index(x, y);
                    f(x as f32 + 0.5, y as f32 + 0.5, &mut l.glass[at]);
                }
            }
        });
    }

    /// The map's glass over `r`: its roads' colour, or its land's (`land`), in its light frame.
    pub(super) fn plate(&mut self, r: (f32, f32, f32, f32), k: f32, land: f32) {
        let (x0, y0, x1, y1) = r;
        let radius = (MAP_CORNER * k).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (hx, hy) = ((x1 - x0) / 2.0 - radius, (y1 - y0) / 2.0 - radius);
        let mark = mark_of(1, &[x0, y0, x1, y1, k, land]);
        self.each_glass((0, 0, self.w, self.h), mark, |_, _| Some(0), |fx, fy, g| {
            let (qx, qy) = ((fx - cx).abs() - hx, (fy - cy).abs() - hy);
            let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius;
            let c = cover(out);
            if c > 0.0 {
                *g = [c, land, cover(-out - MAP_FRAME * k), g[3]];
            }
        });
    }

    /// Makes the glass of a ring round `(cx, cy)` the map's land (1) or its roads (0).
    pub(super) fn ring(&mut self, (cx, cy): (f32, f32), r: f32, thick: f32, from: f32, span: f32, land: f32) {
        let o = r + thick;
        let area = ((cx - o) as i32, (cy - o) as i32, (cx + o) as i32 + 1, (cy + o) as i32 + 1);
        let seen = |x: f32, y: f32| (((x - cx).hypot(y - cy) - r).abs() <= thick / 2.0 + 1.0 + REACH).then_some(0);
        self.each_glass(area, mark_of(2, &[cx, cy, r, thick, from, span, land]), seen, |fx, fy, g| {
            let (dx, dy) = (fx - cx, fy - cy);
            let len = (dx * dx + dy * dy).sqrt();
            let across = cover((len - r).abs() - thick / 2.0);
            if across <= 0.0 {
                return;
            }
            let rel = (dy.atan2(dx).to_degrees() - from).rem_euclid(360.0);
            let per_deg = len * PI / 180.0;
            let along = if rel <= span { 1.0 } else { cover((rel - span).min(360.0 - rel) * per_deg) };
            let c = across * along;
            if c > 0.0 {
                g[1] = land * c + g[1] * (1.0 - c);
            }
        });
    }

    /// A rectangle with round corners, filled by `fill(t)` (t from top to bottom, an even change),
    /// or only its outline `line` wide.
    pub(super) fn round_rect(&mut self, (x0, y0, x1, y1): (f32, f32, f32, f32), r: f32, line: Option<f32>, fill: impl Fn(f32) -> (Col, f32)) {
        let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (hx, hy) = ((x1 - x0) / 2.0 - r, (y1 - y0) / 2.0 - r);
        let mark = [0.0, 0.5, 1.0].into_iter().fold(mark_of(3, &[x0, y0, x1, y1, r, line.unwrap_or(-1.0)]), |m, t| {
            let (c, a) = fill(t);
            stir(m, mark_of(0, &[c[0], c[1], c[2], a]))
        });
        self.each((x0, y0, x1, y1), mark, |fx, fy| {
            let qx = (fx - cx).abs() - hx;
            let qy = (fy - cy).abs() - hy;
            let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
            let c = match line {
                None => cover(out),
                Some(l) => cover(out) * cover(-out - l),
            };
            (c > 0.0).then(|| {
                let (col, a) = fill(((fy - y0) / (y1 - y0)).clamp(0.0, 1.0));
                (col, a * c)
            })
        });
    }

    /// A ring `thick` wide at radius `r` from angle `from` running `span` degrees clockwise (0 =
    /// right, 90 = down), coloured by `col(t)` along it. Where it only goes on, a longer or shorter
    /// one is the same one: a tile there sees its own colours and not where the arc ends.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn arc(&mut self, (cx, cy): (f32, f32), r: f32, thick: f32, from: f32, span: f32, a: f32, col: impl Fn(f32) -> Col) {
        if span <= 0.0 {
            return;
        }
        let o = r + thick;
        let colour = |m: u64, t: f32| col(t.clamp(0.0, 1.0)).iter().fold(m, |m, v| stir(m, (v * 2048.0).round() as u64));
        let seen = |x: f32, y: f32| {
            let (dx, dy) = (x - cx, y - cy);
            let len = (dx * dx + dy * dy).sqrt();
            if (len - r).abs() > thick / 2.0 + 1.0 + REACH {
                return None;
            }
            // How far round the tile goes, with the soft ends.
            let wide = if len > REACH + 1.5 { ((REACH + 1.0) / len).asin().to_degrees() } else { 360.0 };
            let rel = (dy.atan2(dx).to_degrees() - from).rem_euclid(360.0);
            let (first, last) = (rel - wide, rel + wide);
            if first > span && last < 360.0 {
                return None;
            }
            let colours = colour(colour(0, first / span), last / span);
            let whole = first > 0.0 && last < span;
            Some(if whole { colours } else { stir(mark_of(1, &[from, span]), colour(colour(colours, 0.0), 1.0)) })
        };
        self.each_seen((cx - o, cy - o, cx + o, cy + o), mark_of(4, &[cx, cy, r, thick, a]), seen, |fx, fy| {
            let (dx, dy) = (fx - cx, fy - cy);
            let len = (dx * dx + dy * dy).sqrt();
            let cr = cover((len - r).abs() - thick / 2.0);
            if cr <= 0.0 {
                return None;
            }
            let ang = dy.atan2(dx).to_degrees();
            let rel = (ang - from).rem_euclid(360.0);
            let per_deg = len * PI / 180.0;
            let ca = if rel <= span {
                cover(-(span - rel) * per_deg).min(cover(-rel * per_deg))
            } else {
                cover((rel - span) * per_deg).max(cover((360.0 - rel) * per_deg))
            };
            let t = (rel / span).clamp(0.0, 1.0);
            (ca > 0.0).then(|| (col(t), a * cr * ca))
        });
    }

    pub(super) fn line(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32), w: f32, c: Col, a: f32) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let ll = (dx * dx + dy * dy).max(1e-6);
        let off = |fx: f32, fy: f32| {
            let t = (((fx - x0) * dx + (fy - y0) * dy) / ll).clamp(0.0, 1.0);
            let (px, py) = (x0 + dx * t - fx, y0 + dy * t - fy);
            (px * px + py * py).sqrt() - w / 2.0
        };
        let mark = mark_of(5, &[x0, y0, x1, y1, w, c[0], c[1], c[2], a]);
        let seen = |x: f32, y: f32| (off(x, y) <= 1.0 + REACH).then_some(0);
        self.each_seen((x0.min(x1) - w, y0.min(y1) - w, x0.max(x1) + w, y0.max(y1) + w), mark, seen, |fx, fy| {
            let cv = cover(off(fx, fy));
            (cv > 0.0).then_some((c, a * cv))
        });
    }

    pub(super) fn circle(&mut self, (cx, cy): (f32, f32), r: f32, c: Col, a: f32) {
        self.each((cx - r, cy - r, cx + r, cy + r), mark_of(6, &[cx, cy, r, c[0], c[1], c[2], a]), |fx, fy| {
            let cv = cover(((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() - r);
            (cv > 0.0).then_some((c, a * cv))
        });
    }

    /// A convex polygon (points in order), 4 x 4 samples a pixel.
    pub(super) fn poly(&mut self, pts: &[(f32, f32)], c: Col, a: f32) {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in pts {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let n = pts.len();
        let inside = |x: f32, y: f32| {
            let mut sign = 0.0f32;
            for i in 0..n {
                let (ax, ay) = pts[i];
                let (bx, by) = pts[(i + 1) % n];
                let cr = (bx - ax) * (y - ay) - (by - ay) * (x - ax);
                if cr != 0.0 {
                    if sign == 0.0 {
                        sign = cr.signum();
                    } else if cr.signum() != sign {
                        return false;
                    }
                }
            }
            true
        };
        // How far outside the polygon a point is at least (negative: how far inside).
        let twice: f32 = (0..n).map(|i| pts[i].0 * pts[(i + 1) % n].1 - pts[(i + 1) % n].0 * pts[i].1).sum();
        let way = if twice < 0.0 { 1.0 } else { -1.0 };
        let outside = |x: f32, y: f32| {
            let mut most = f32::MIN;
            for i in 0..n {
                let (ax, ay) = pts[i];
                let (dx, dy) = (pts[(i + 1) % n].0 - ax, pts[(i + 1) % n].1 - ay);
                let long = (dx * dx + dy * dy).sqrt();
                if long > 0.01 {
                    most = most.max(way * (dx * (y - ay) - dy * (x - ax)) / long);
                }
            }
            if twice.abs() < 0.5 { 0.0 } else { most }
        };
        let mark = pts.iter().fold(mark_of(7, &[c[0], c[1], c[2], a]), |m, p| stir(m, mark_of(0, &[p.0, p.1])));
        let seen = |x: f32, y: f32| (outside(x, y) <= 1.0 + REACH).then_some(0);
        self.each_seen((x0, y0, x1, y1), mark, seen, |fx, fy| {
            // The samples lie within 0.54 of the middle.
            let out = outside(fx, fy);
            if out > 0.7 {
                return None;
            }
            if out < -0.7 {
                return Some((c, a));
            }
            let mut hit = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    if inside(fx - 0.5 + (sx as f32 + 0.5) / 4.0, fy - 0.5 + (sy as f32 + 0.5) / 4.0) {
                        hit += 1;
                    }
                }
            }
            (hit > 0).then(|| (c, a * hit as f32 / 16.0))
        });
    }

    /// Has the light things in `r` stay light on the day's glass too (they lie on a dark box).
    pub(super) fn keep_light(&mut self, (x0, y0, x1, y1): (f32, f32, f32, f32)) {
        self.each_glass((x0 as i32, y0 as i32, x1.ceil() as i32, y1.ceil() as i32), mark_of(8, &[x0, y0, x1, y1]), |_, _| Some(0), |_, _, g| g[3] = 0.0);
    }

    /// No glass at all.
    pub(super) fn bare(&mut self) {
        self.each_glass((0, 0, self.w, self.h), mark_of(9, &[]), |_, _| Some(0), |_, _, g| *g = [0.0; 4]);
    }

    /// The pixels as [`Rgba`] has them, for those from (x0, y0) to before (x1, y1).
    fn to_bytes(&self, (x0, y0, x1, y1): (i32, i32, i32, i32), pixels: &mut [[u8; 4]], glass: &mut [[u8; 4]]) {
        let u = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        for y in y0..y1 {
            let (from, to) = ((y * self.w + x0) as usize, (y * self.w + x1) as usize);
            for at in from..to {
                let (p, g) = (&self.px[at], &self.glass[at]);
                let drawn = p[3] > 0.0;
                pixels[at] = if drawn { [u(p[0] / p[3]), u(p[1] / p[3]), u(p[2] / p[3]), u(p[3])] } else { [0; 4] };
                glass[at] = [u(g[0]), u(g[1]), u(g[2]), if drawn { u(g[3] / p[3]) } else { 0 }];
            }
        }
    }

    pub(super) fn picture(&self) -> Rgba {
        let mut out = Rgba { width: self.w as u32, height: self.h as u32, pixels: vec![[0; 4]; self.px.len()], glass: vec![[0; 4]; self.px.len()] };
        self.to_bytes((0, 0, self.w, self.h), &mut out.pixels, &mut out.glass);
        out
    }
}

/// A part of the gauge's picture (the gauge, its key panel, the route), as it was last drawn.
#[derive(Default)]
pub(super) struct Sheet {
    layer: Option<Layer>,
    marking: bool,
    /// What each tile shows, and when it last changed.
    marks: Vec<u64>,
    changed: Vec<u64>,
    /// [`Rgba::pixels`] and [`Rgba::glass`].
    pixels: Vec<[u8; 4]>,
    glass: Vec<[u8; 4]>,
}

impl Sheet {
    /// The layer to draw on, as it was if it was as large; the drawing gives it back.
    pub(super) fn layer(&mut self, w: u32, h: u32) -> Layer {
        let mut l = match self.layer.take() {
            Some(l) if (l.w, l.h) == (w as i32, h as i32) => l,
            _ => {
                let l = Layer::new(w, h);
                // Nothing is on it, as the empty marks say.
                self.marks = vec![0; l.marks.len()];
                self.changed = vec![0; l.marks.len()];
                self.pixels = vec![[0; 4]; l.px.len()];
                self.glass = vec![[0; 4]; l.px.len()];
                l
            }
        };
        l.marking = self.marking;
        if self.marking {
            l.marks.fill(0);
        }
        l
    }

    /// Brings it to what `draw` draws, at `now` (a number that only grows).
    pub(super) fn redraw(&mut self, now: u64, draw: impl Fn(&mut Sheet) -> Option<Layer>) -> Option<()> {
        self.marking = true;
        let mut l = draw(self)?;
        let mut any = false;
        for at in 0..l.marks.len() {
            l.stale[at] = l.marks[at] != self.marks[at];
            if l.stale[at] {
                any = true;
                let (x0, y0, x1, y1) = l.tile(at);
                for y in y0..y1 {
                    let row = (y * l.w + x0) as usize..(y * l.w + x1) as usize;
                    l.px[row.clone()].fill([0.0; 4]);
                    l.glass[row].fill([0.0; 4]);
                }
            }
        }
        self.layer = Some(l);
        if !any {
            return Some(());
        }
        self.marking = false;
        let l = draw(self)?;
        for at in (0..l.marks.len()).filter(|&at| l.stale[at]) {
            l.to_bytes(l.tile(at), &mut self.pixels, &mut self.glass);
            self.marks[at] = l.marks[at];
            self.changed[at] = now;
        }
        self.layer = Some(l);
        Some(())
    }

    pub(super) fn size(&self) -> (i32, i32) {
        self.layer.as_ref().map_or((0, 0), |l| (l.w, l.h))
    }

    /// Copies what changed after `since` (all of it if `None`) into `out`, with its upper left
    /// corner at `at`.
    pub(super) fn copy_to(&self, out: &mut Rgba, at: (i32, i32), since: Option<u64>) {
        let Some(l) = &self.layer else { return };
        for i in (0..self.changed.len()).filter(|&i| since.is_none_or(|t| self.changed[i] > t)) {
            let (x0, y0, x1, y1) = l.tile(i);
            for y in y0..y1 {
                let from = (y * l.w + x0) as usize..(y * l.w + x1) as usize;
                let to = ((y + at.1) * out.width as i32 + x0 + at.0) as usize;
                let to = to..to + from.len();
                out.pixels[to.clone()].copy_from_slice(&self.pixels[from.clone()]);
                out.glass[to].copy_from_slice(&self.glass[from]);
            }
        }
    }

    /// How much of it was drawn at `now`.
    #[cfg(test)]
    pub(super) fn drawn_last(&self, now: u64) -> f32 {
        self.changed.iter().filter(|&&at| at == now).count() as f32 / self.changed.len() as f32
    }

    #[cfg(test)]
    pub(super) fn drawn(draw: impl Fn(&mut Sheet) -> Option<Layer>) -> Option<Layer> {
        draw(&mut Sheet::default())
    }
}

/// A text drawn once: how much of each pixel it covers.
struct Written {
    /// Its own number, and how wide and how high it is.
    mark: u64,
    size: (i32, i32),
    /// Two pixels wider and higher than that, the top row first.
    covers: Vec<u8>,
}

/// The texts this thread has drawn (Windows' text drawing takes its time, and the same few come
/// again and again).
#[derive(Default)]
struct Texts {
    written: HashMap<Face, HashMap<String, Rc<Written>>>,
    sizes: HashMap<Face, HashMap<String, (i32, i32)>>,
    fitted: HashMap<(Face, i32), HashMap<String, String>>,
    /// How much all of them take, about.
    bytes: usize,
    canvas: Option<Canvas>,
}

/// When so much is kept, all of it goes.
const TEXTS_MOST: usize = 8 << 20;

impl Texts {
    fn room_for(&mut self, bytes: usize) {
        self.bytes += bytes + 100;
        if self.bytes > TEXTS_MOST {
            self.written.clear();
            self.sizes.clear();
            self.fitted.clear();
            self.bytes = bytes + 100;
        }
    }

    /// A canvas of at least that size.
    fn canvas(&mut self, w: u32, h: u32) -> Option<&mut Canvas> {
        if self.canvas.as_ref().is_none_or(|c| c.width < w || c.height < h) {
            let (kw, kh) = self.canvas.as_ref().map_or((64, 32), |c| (c.width, c.height));
            self.canvas = Canvas::new(w.max(kw), h.max(kh));
        }
        self.canvas.as_mut()
    }

    fn size(&mut self, text: &str, face: Face) -> (i32, i32) {
        if let Some(&size) = self.sizes.get(&face).and_then(|t| t.get(text)) {
            return size;
        }
        let size = self.canvas(1, 1).map_or((0, 0), |c| c.text_size(text, face));
        self.room_for(text.len());
        self.sizes.entry(face).or_default().insert(text.to_owned(), size);
        size
    }

    fn write(&mut self, text: &str, face: Face) -> Option<Rc<Written>> {
        if let Some(t) = self.written.get(&face).and_then(|t| t.get(text)) {
            return Some(t.clone());
        }
        let size = self.size(text, face);
        let (w, h) = ((size.0 + 2).max(1) as u32, (size.1 + 2).max(1) as u32);
        let c = self.canvas(w, h)?;
        c.fill_rect(0, 0, w, h, (0, 0, 0));
        c.text_plain(0, 0, text, face);
        let row = c.width as usize * 4;
        let covers = c.bgra().chunks_exact(row).take(h as usize).flat_map(|r| r.chunks_exact(4).take(w as usize).map(|p| p[1])).collect();
        let mark = stir(mark_of_text(text), u64::from(face.px) << 1 | u64::from(face.bold));
        let t = Rc::new(Written { mark, size, covers });
        self.room_for((w * h) as usize);
        self.written.entry(face).or_default().insert(text.to_owned(), t.clone());
        Some(t)
    }

    fn fit(&mut self, text: &str, face: Face, room: i32) -> String {
        if let Some(t) = self.fitted.get(&(face, room)).and_then(|t| t.get(text)) {
            return t.clone();
        }
        let fitted = self.canvas(1, 1).map_or_else(String::new, |c| c.fitted(text, face, room));
        self.room_for(2 * text.len());
        self.fitted.entry((face, room)).or_default().insert(text.to_owned(), fitted.clone());
        fitted
    }
}

thread_local! {
    static TEXTS: RefCell<Texts> = RefCell::default();
}

/// Text: GDI draws it white on black, whose coverage then lays the colour over the layer.
pub(super) struct Pen;

impl Pen {
    /// How wide and how high `s` is, in pixels.
    pub(super) fn size(&self, s: &str, face: Face) -> (i32, i32) {
        TEXTS.with_borrow_mut(|t| t.size(s, face))
    }

    /// `s` with its middle at height `mid`, at `x` by `align` (0 left edge, 0.5 middle, 1 right
    /// edge). How wide it is.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn text(&mut self, l: &mut Layer, s: &str, face: Face, x: f32, mid: f32, align: f32, c: Col, a: f32) -> f32 {
        if s.is_empty() || a <= 0.0 {
            return 0.0;
        }
        let Some(t) = TEXTS.with_borrow_mut(|t| t.write(s, face)) else { return 0.0 };
        let (tw, th) = t.size;
        let left = (x - tw as f32 * align).round() as i32;
        let top = (mid - th as f32 / 2.0).round() as i32;
        // Light text on the glass turns dark on the day's, as the game's own does.
        let ink = f32::from(u8::from(c[0] + c[1] + c[2] > 1.2));
        let mark = stir(t.mark, mark_of(10, &[left as f32, top as f32, c[0], c[1], c[2], a]));
        l.tiles((left, top, left + tw + 2, top + th + 2), mark, |_, _| Some(0), |l, (x0, y0, x1, y1)| {
            for y in y0..y1 {
                let row = ((y - top) * (tw + 2)) as usize;
                for (x, &cv) in (x0..x1).zip(&t.covers[row + (x0 - left) as usize..row + (x1 - left) as usize]) {
                    if cv > 0 {
                        l.lay(x, y, c, f32::from(cv) / 255.0 * a, ink);
                    }
                }
            }
        });
        tw as f32
    }

    /// As much of `s` as fits in `room`.
    pub(super) fn fitted(&mut self, s: &str, face: Face, room: f32) -> String {
        TEXTS.with_borrow_mut(|t| t.fit(s, face, room as i32))
    }
}
