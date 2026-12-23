//! The drawings both apps share: the emblems of the desktop, the seal that
//! belongs to one address and the engraving of a note. They leave here as
//! plain lines, so that Kotlin and Swift need nothing but a pen.
//!
//! `art/emblems.txt` and `art/signs.txt` are the paths of the desktop
//! (`ui/src/emblem.ts`, `ui/src/engrave.ts`), one per row.
use std::f32::consts::TAU;

/// Points one after the other: x, y, x, y.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PenLine { pub xy: Vec<f32>, pub closed: bool }

/// On a square of 24. `body` is filled by the even-odd rule, `line` and
/// `fine` are drawn. `turn`: degrees around the middle.
#[derive(Clone, Debug, uniffi::Record)]
pub struct EmblemArt { pub turn: f32, pub line: Vec<PenLine>, pub body: Vec<PenLine>, pub fine: Vec<PenLine> }

/// Around 0, 0 with a radius of 100.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SealArt { pub code: Vec<PenLine>, pub ink: Vec<PenLine>, pub star: Vec<PenLine>, pub sign: Vec<PenLine> }

/// What is under an emblem struck as a medal, around 0, 0 with a radius of 60.
#[derive(Clone, Debug, uniffi::Record)]
pub struct MedalArt { pub ground: Vec<PenLine>, pub mill: Vec<PenLine>, pub band: Vec<PenLine> }

#[derive(Clone, Debug, uniffi::Record)]
pub struct PlateArt { pub field: Vec<PenLine>, pub edge: Vec<PenLine> }

fn at(b: &[u8], i: usize) -> f32 { b.get(i).copied().map_or(0.0, f32::from) }
fn curve(n: usize, closed: bool, f: impl Fn(f32) -> (f32, f32)) -> PenLine {
    let last = if closed { n } else { n.saturating_add(1) };
    let mut xy = Vec::with_capacity(last.saturating_mul(2));
    #[allow(clippy::cast_precision_loss)]
    for i in 0..last { let (x, y) = f(i as f32 / n as f32); xy.push(x); xy.push(y); }
    PenLine { xy, closed }
}
fn stroke(x: f32, y: f32, u: f32, v: f32) -> PenLine { PenLine { xy: vec![x, y, u, v], closed: false } }

// ---- reading paths ----

struct Pen<'a> { text: &'a [u8], at: usize }
impl Pen<'_> {
    fn skip(&mut self) { while self.text.get(self.at).is_some_and(|c| matches!(c, b' ' | b',')) { self.at += 1; } }
    fn command(&mut self) -> Option<u8> { self.skip(); let c = *self.text.get(self.at)?; if c.is_ascii_alphabetic() { self.at += 1; Some(c) } else { None } }
    fn number(&mut self) -> Option<f32> {
        self.skip();
        let from = self.at;
        let mut dot = false;
        while let Some(c) = self.text.get(self.at) {
            match c { b'-' if self.at == from => {}, b'.' if !dot => dot = true, b'0'..=b'9' => {}, _ => break }
            self.at += 1;
        }
        core::str::from_utf8(self.text.get(from..self.at)?).ok()?.parse().ok()
    }
    fn flag(&mut self) -> Option<bool> { self.skip(); let c = *self.text.get(self.at)?; self.at += 1; match c { b'0' => Some(false), b'1' => Some(true), _ => None } }
}

/// SVG path to lines: M L H V C S A Z, also the small letters. None: not one.
fn path(text: &str) -> Option<Vec<PenLine>> {
    let mut p = Pen { text: text.as_bytes(), at: 0 };
    let (mut out, mut now): (Vec<PenLine>, Vec<f32>) = (Vec::new(), Vec::new());
    let (mut x, mut y, mut x0, mut y0) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    // The last control point, for S.
    let (mut cx, mut cy) = (0.0f32, 0.0f32);
    let mut c = 0u8;
    loop {
        p.skip();
        if p.at >= p.text.len() { break; }
        if let Some(n) = p.command() { c = n; } else if c == b'M' { c = b'L'; } else if c == b'm' { c = b'l'; }
        let small = c.is_ascii_lowercase();
        let (ox, oy) = if small { (x, y) } else { (0.0, 0.0) };
        let mut curved = false;
        match c.to_ascii_uppercase() {
            b'M' => {
                if now.len() > 2 { out.push(PenLine { xy: core::mem::take(&mut now), closed: false }); }
                now.clear();
                x = ox + p.number()?; y = oy + p.number()?; x0 = x; y0 = y;
                now.extend([x, y]);
            }
            b'L' => { x = ox + p.number()?; y = oy + p.number()?; now.extend([x, y]); }
            b'H' => { x = ox + p.number()?; now.extend([x, y]); }
            b'V' => { y = oy + p.number()?; now.extend([x, y]); }
            k @ (b'C' | b'S') => {
                let (ax, ay) = if k == b'C' { (ox + p.number()?, oy + p.number()?) } else { (2.0 * x - cx, 2.0 * y - cy) };
                let (bx, by) = (ox + p.number()?, oy + p.number()?);
                let (ex, ey) = (ox + p.number()?, oy + p.number()?);
                for i in 1..=14u8 {
                    let t = f32::from(i) / 14.0; let u = 1.0 - t;
                    let mix = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
                    now.extend([mix(x, ax, bx, ex), mix(y, ay, by, ey)]);
                }
                (x, y, cx, cy) = (ex, ey, bx, by); curved = true;
            }
            b'A' => {
                let (rx, ry, tilt) = (p.number()?, p.number()?, p.number()?.to_radians());
                let (large, sweep) = (p.flag()?, p.flag()?);
                let (ex, ey) = (ox + p.number()?, oy + p.number()?);
                arc(&mut now, (x, y), (rx, ry), tilt, large, sweep, (ex, ey));
                (x, y) = (ex, ey);
            }
            b'Z' => {
                if now.len() > 2 { out.push(PenLine { xy: core::mem::take(&mut now), closed: true }); }
                now.clear(); (x, y) = (x0, y0);
                // What follows without M starts here again.
                now.extend([x, y]);
                c = 0;
            }
            _ => return None,
        }
        if !curved { (cx, cy) = (x, y); }
    }
    if now.len() > 2 { out.push(PenLine { xy: now, closed: false }); }
    (!out.is_empty()).then_some(out)
}
/// The way of the SVG standard, appendix B.2.4.
fn arc(out: &mut Vec<f32>, (x1, y1): (f32, f32), (rx, ry): (f32, f32), tilt: f32, large: bool, sweep: bool, (x2, y2): (f32, f32)) {
    let (s, c) = tilt.sin_cos();
    let (dx, dy) = ((x1 - x2) / 2.0, (y1 - y2) / 2.0);
    let (px, py) = (c * dx + s * dy, c * dy - s * dx);
    if rx == 0.0 || ry == 0.0 || (px == 0.0 && py == 0.0) { out.extend([x2, y2]); return; }
    let grow = ((px / rx).powi(2) + (py / ry).powi(2)).sqrt().max(1.0);
    let (rx, ry) = (rx.abs() * grow, ry.abs() * grow);
    let below = (rx * py).powi(2) + (ry * px).powi(2);
    let k = (((rx * ry).powi(2) - below).max(0.0) / below).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (qx, qy) = (k * rx * py / ry, -k * ry * px / rx);
    let (mx, my) = (c * qx - s * qy + (x1 + x2) / 2.0, s * qx + c * qy + (y1 + y2) / 2.0);
    let from = ((py - qy) / ry).atan2((px - qx) / rx);
    let mut by = ((-py - qy) / ry).atan2((-px - qx) / rx) - from;
    if sweep && by < 0.0 { by += TAU; } else if !sweep && by > 0.0 { by -= TAU; }
    let mut i = 1.0f32;
    let steps = (by.abs() / 0.16).ceil().max(2.0);
    while i <= steps {
        let (q, p) = (from + by * i / steps).sin_cos();
        out.extend([mx + rx * p * c - ry * q * s, my + rx * p * s + ry * q * c]);
        i += 1.0;
    }
}
fn moved(mut o: Vec<PenLine>, scale: f32, shift: f32) -> Vec<PenLine> {
    for l in &mut o { for v in &mut l.xy { *v = *v * scale + shift; } }
    o
}

// ---- emblems and medals ----

const EMBLEMS: &str = include_str!("art/emblems.txt");
const SIGNS: &str = include_str!("art/signs.txt");

/// home, send, receive, history, private, offline, zones, budgets, safe,
/// programs, earn, node, recovery, validator, settings.
#[uniffi::export]
pub fn emblem(name: &str) -> Option<EmblemArt> {
    let mut row = EMBLEMS.lines().map(|l| l.split('|')).find_map(|mut l| (l.next() == Some(name)).then_some(l))?;
    Some(EmblemArt { turn: row.next()?.parse().ok()?, line: path(row.next()?)?, body: path(row.next()?)?, fine: path(row.next()?)? })
}
/// Interlaced waves on a circle, as cut by a rose engine.
fn ring_band(inner: f32, outer: f32, waves: f32, strands: u8) -> Vec<PenLine> {
    let (mid, amp) = (f32::midpoint(inner, outer), (outer - inner) / 2.0);
    (0..strands).map(|k| curve(400, true, |t| {
        let r = mid + amp * (waves * t * TAU + f32::from(k) / f32::from(strands) * TAU).sin();
        let (s, c) = (t * TAU).sin_cos();
        (r * c, r * s)
    })).collect()
}
#[uniffi::export]
pub fn medal() -> MedalArt {
    let spoke = |i: u8, a: f32, b: f32| { let (s, c) = (f32::from(i) / 120.0 * TAU).sin_cos(); stroke(a * c, a * s, b * c, b * s) };
    MedalArt {
        ground: (0..120).map(|i| spoke(i, 39.0, if i % 2 == 1 { 30.0 } else { 22.0 })).collect(),
        mill: (0..120).map(|i| spoke(i, 58.3, 55.8)).collect(),
        band: ring_band(48.5, 54.5, 40.0, 3),
    }
}

// ---- what belongs to one address ----

/// Spreads an address over 32 small numbers, as the desktop does, so that a
/// seal looks the same everywhere. For drawing only: not a check.
fn spread(text: &str) -> [u8; 32] {
    let (mut a, mut b, mut c, mut d) = (0x9e37_79b9_u32, 0x243f_6a88_u32, 0xb7e1_5162_u32, 0x3c6e_f372_u32);
    for k in text.encode_utf16().map(u32::from) {
        a = b ^ (a ^ k).wrapping_mul(597_399_067); b = c ^ (b ^ k).wrapping_mul(2_869_860_233);
        c = d ^ (c ^ k).wrapping_mul(951_274_213); d = a ^ (d ^ k).wrapping_mul(2_716_044_179);
    }
    let mut out = [0u8; 32];
    for four in out.chunks_mut(4) {
        a = (a ^ (a >> 15)).wrapping_mul(2_246_822_507) ^ b; b = (b ^ (b >> 13)).wrapping_mul(3_266_489_909) ^ c;
        c = (c ^ (c >> 16)).wrapping_mul(597_399_067) ^ d; d = (d ^ (d >> 14)).wrapping_mul(951_274_213) ^ a;
        four.copy_from_slice(&(a ^ b ^ c ^ d).to_le_bytes());
    }
    out
}
fn lobed(size: f32, lobes: u8, depth: f32, phase: f32, turn: f32) -> PenLine {
    let n = f32::from(lobes);
    curve(usize::from(lobes).saturating_mul(26), true, |t| {
        let a = t * TAU;
        let r = size * (1.0 - depth / 2.0 + depth / 2.0 * (n * a + phase).cos());
        let (s, c) = (a + turn).sin_cos();
        (r * c, r * s)
    })
}
/// One changed letter redraws all of it. `small`: only what can be told
/// apart in a list, the outline and the sign.
#[uniffi::export]
pub fn seal(address: &str, small: bool) -> SealArt {
    let b = spread(address);
    let byte = |i: usize| b.get(i).copied().unwrap_or(0);
    let sign = SIGNS.lines().nth(usize::from(byte(0) % 16)).and_then(path).unwrap_or_default();
    let (petals, turn) = (5 + byte(1) % 9, at(&b, 2) / 255.0 * TAU);
    if small {
        return SealArt { code: Vec::new(), ink: vec![lobed(95.0, petals, 0.14 + f32::from(byte(3) % 3) * 0.05, 0.0, turn)], star: Vec::new(), sign: moved(sign, 4.25, -51.0) };
    }
    let code = (0..64u8).map(|i| {
        let (s, c) = (f32::from(i) / 64.0 * TAU - TAU / 4.0).sin_cos();
        let end = 97.0 - 2.5 - 3.2 * f32::from(byte(8 + usize::from(i >> 2)) >> ((i & 3) * 2) & 3);
        stroke(97.0 * c, 97.0 * s, end * c, end * s)
    }).collect();
    let (strands, depth) = (5 + byte(3) % 4, 0.26 + f32::from(byte(4) % 5) * 0.045);
    let ink = (0..strands).map(|k| lobed(83.0, petals, depth, f32::from(k) / f32::from(strands) * TAU, turn)).collect();
    let (inner, copies) = (3 + byte(5) % 6, 9 + byte(6) % 4);
    let twist = if byte(7) % 2 == 1 { TAU } else { -TAU } / f32::from(inner) / f32::from(copies);
    let star = (0..copies).map(|k| lobed(56.0 - f32::from(k) * 2.1, inner, 0.18, 0.0, turn + f32::from(k) * twist)).collect();
    SealArt { code, ink, star, sign: moved(sign, 1.45, -17.4) }
}
/// The engraving of a note of this size: a frame of waves and a field of
/// lines that bend around the seal, whose middle is at `focus` of the width.
#[uniffi::export]
pub fn note_plate(width: f32, height: f32, seed: &str, focus: f32) -> PlateArt {
    let (w, h) = (width.clamp(80.0, 600.0), height.clamp(60.0, 400.0));
    let b = spread(seed);
    let (p1, p2, ph) = (90.0 + at(&b, 0) % 60.0, 190.0 + at(&b, 1) % 90.0, at(&b, 2) / 255.0 * TAU);
    let (cx, cy, size) = (w * focus, h / 2.0, h * 0.42);
    let mut field = Vec::new();
    let mut r = 0.0f32;
    while 22.0 + r * 5.0 <= h - 22.0 {
        let y0 = 22.0 + r * 5.0;
        field.push(curve(60, false, |t| {
            let (x, dy) = (14.0 + (w - 28.0) * t, y0 - cy);
            let q = (x - cx).hypot(dy) / size;
            let push = (-q * q * 0.9).exp() * dy * 0.55 * (1.0 - (dy.abs() / (h / 2.0 - 15.0)).powi(2)).max(0.0);
            (x, y0 + push + 3.4 * (x / p1 * TAU + ph + r * 0.22).sin() + 2.6 * (x / p2 * TAU - r * 0.13).sin())
        }));
        r += 1.0;
    }
    let mut edge = Vec::new();
    for k in [0.0f32, 1.0, 2.0] {
        let wave = move |v: f32| 4.5 * (v / 14.0 * TAU + k / 3.0 * TAU).sin();
        for y in [9.5, h - 9.5] { edge.push(curve(160, false, |t| { let x = 5.0 + (w - 10.0) * t; (x, y + wave(x)) })); }
        for x in [9.5, w - 9.5] { edge.push(curve(80, false, |t| { let y = 5.0 + (h - 10.0) * t; (x + wave(y), y) })); }
    }
    PlateArt { field, edge }
}

/// Where a note ends of which `part` is left, from the top to the bottom;
/// both from 0 to 1. Uneven, as fire leaves paper.
#[uniffi::export]
pub fn burnt_edge(part: f32, seed: &str) -> Vec<f32> {
    let b = spread(seed);
    let part = part.clamp(0.0, 1.0);
    let whole = part >= 1.0 || part <= 0.0;
    (0..=44u8).flat_map(|i| {
        let rough = f32::from(b.get(usize::from(i % 32)).copied().unwrap_or(0) & 31) / 31.0 - 0.5;
        let off = if whole { 0.0 } else { (rough * 1.3 + (f32::from(i) * 0.43 + at(&b, 3)).sin() * 1.1) / 100.0 };
        [(part + off).clamp(0.0, 1.0), f32::from(i) / 44.0]
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn inside(o: &[PenLine], from: f32, to: f32) { for l in o { assert!(l.xy.len() >= 4 && l.xy.len() % 2 == 0); assert!(l.xy.iter().all(|v| v.is_finite() && *v >= from && *v <= to), "{l:?}"); } }

    #[test]
    fn every_emblem_can_be_drawn() {
        for n in ["home", "send", "receive", "history", "private", "offline", "zones", "budgets", "safe", "programs", "earn", "node", "recovery", "validator", "settings"] {
            let e = emblem(n).unwrap_or_else(|| panic!("{n}"));
            for part in [&e.line, &e.body, &e.fine] { inside(part, -0.2, 24.2); }
        }
        assert!(emblem("moon").is_none());
        assert_eq!(SIGNS.lines().filter_map(path).count(), 16);
    }
    #[test]
    fn paths_are_read_as_svg_does() {
        // Half a circle above, then back along the ground.
        let p = path("M-1 0a1 1 0 0 1 2 0zm0 3h2v1").unwrap();
        assert_eq!((p.len(), p[0].closed, p[1].closed), (2, true, false));
        assert!(p[0].xy.chunks(2).all(|q| (q[0].hypot(q[1]) - 1.0).abs() < 1e-4 && q[1] < 1e-4), "{:?}", p[0]);
        assert_eq!(p[1].xy, [-1.0, 3.0, 1.0, 3.0, 1.0, 4.0]);
        assert!(path("M1 1Q2 2 3 3").is_none() && path("").is_none() && path("M1").is_none());
    }
    #[test]
    fn a_seal_is_the_one_the_desktop_draws() {
        // Worked out by the desktop's own function.
        assert_eq!(spread("bhr1q7m4x9dz")[..8], [38, 149, 1, 1, 136, 110, 233, 107]);
        assert_eq!(spread("")[24..], [29, 47, 255, 64, 141, 170, 182, 15]);
        let (a, b) = (seal("bhr1q7m4x9dz", false), seal("bhr1q7m4x9dy", false));
        assert!(a != b && a == seal("bhr1q7m4x9dz", false) && a.code.len() == 64);
        for s in [&a, &b, &seal("x", true)] { for p in [&s.code, &s.ink, &s.star, &s.sign] { inside(p, -100.0, 100.0); } }
    }
    #[test]
    fn a_note_burns_from_the_right() {
        let e = burnt_edge(0.5, "bhr1");
        assert!(e.len() == 90 && e.chunks(2).all(|q| (q[0] - 0.5).abs() < 0.02) && e[1] == 0.0 && e[89] == 1.0);
        assert!(burnt_edge(2.0, "x").chunks(2).all(|q| q[0] == 1.0));
    }
    #[test]
    fn a_note_stays_inside_its_edge() {
        let p = note_plate(206.0, 112.0, "bhr1", 0.8);
        for part in [&p.field, &p.edge] { for l in part { for q in l.xy.chunks(2) { assert!(q[0] >= 0.0 && q[0] <= 206.0 && q[1] >= 0.0 && q[1] <= 112.0, "{q:?}"); } } }
    }
}
