// SPDX-License-Identifier: AGPL-3.0-only
//! One LUT drives both the live preview (WebGL) and the export (FFmpeg's
//! `lut3d`), so what you see is what you export. It holds the whole tonal
//! and colour transform, correction before look, in this order: the
//! footage decoded to linear light (its colour space, or a camera LUT) →
//! exposure and white balance there → into Rec. 709, highlights rolled off
//! → contrast, tonal ranges, saturation and vibrance → colour wheels (lift,
//! gamma, gain) → curves → hue, saturation and luminance by range (keyed on
//! the colours as shot) → the user's creative LUT → the look (at its
//! strength) → skin protection and skin changes → density → fade →
//! intensity → highlight roll-off. Noise reduction, clarity, vignette,
//! sharpening and grain depend on where a pixel is, so they aren't in the
//! LUT: they are FFmpeg filters around it (the vignette a mask laid over
//! the picture), reported for the preview to draw.
//!
//! The file is standard Adobe/Resolve .cube (DOMAIN 0..1, Rec. 709 in and
//! out, red changing fastest), values printed with six decimals, named by a
//! hash of its text: the same grade always makes the same file.

use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::colorspace::{
    ease_to_white, inverse_oetf709, oetf709, ColorSpace, InputTransform, LUMA,
};
use crate::error::{invalid, not_found, Result};
use crate::faces::Face;
use crate::grade::{Grade, HslShift, Points, SkinTone, Wheel, Wheels, RANGES};
use crate::model::{Edit, TimelineSegment};
use crate::project::Project;

pub const SIZES: [usize; 3] = [17, 33, 65];
/// The size the export and the preview use unless asked otherwise.
pub const DEFAULT_SIZE: usize = 33;

/// Rec. 709 signal of 18% grey: contrast turns around it.
const PIVOT: f64 = 0.409;

#[derive(Debug, Clone, PartialEq)]
pub struct Cube {
    /// Points per side (3D) or entries (1D).
    pub size: usize,
    pub three_d: bool,
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// Red changes fastest (3D).
    pub data: Vec<[f64; 3]>,
}

/// Read .cube text (3D or 1D; `TITLE`, `DOMAIN_MIN`/`MAX`,
/// `LUT_*_INPUT_RANGE` and `#` comments understood).
pub fn parse_cube(text: &str) -> std::result::Result<Cube, String> {
    let mut size: Option<(usize, bool)> = None;
    let mut min = [0.0; 3];
    let mut max = [1.0; 3];
    let mut data: Vec<[f64; 3]> = Vec::new();
    let numbers = |rest: &str, n: usize, line: usize| -> std::result::Result<Vec<f64>, String> {
        let v: Vec<f64> = rest
            .split_whitespace()
            .map(str::parse::<f64>)
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| format!("line {line} has something that isn't a number"))?;
        if v.len() != n || v.iter().any(|x| !x.is_finite()) {
            return Err(format!("line {line} should have {n} numbers"));
        }
        Ok(v)
    };
    for (k, raw) in text.lines().enumerate() {
        let line = k + 1;
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with("TITLE") {
            continue;
        }
        let (word, rest) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
        match word {
            "LUT_3D_SIZE" | "LUT_1D_SIZE" => {
                let n = numbers(rest, 1, line)?[0];
                let three_d = word == "LUT_3D_SIZE";
                let limit = if three_d { 256.0 } else { 65536.0 };
                if n.fract() != 0.0 || n < 2.0 || n > limit {
                    return Err(format!("{word} must be a whole number from 2 to {limit}"));
                }
                size = Some((n as usize, three_d));
            }
            "DOMAIN_MIN" => min = to3(&numbers(rest, 3, line)?),
            "DOMAIN_MAX" => max = to3(&numbers(rest, 3, line)?),
            "LUT_3D_INPUT_RANGE" | "LUT_1D_INPUT_RANGE" => {
                let v = numbers(rest, 2, line)?;
                min = [v[0]; 3];
                max = [v[1]; 3];
            }
            w if w
                .starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.' || c == '+') =>
            {
                data.push(to3(&numbers(l, 3, line)?));
            }
            // Other keywords (LUT_IN_VIDEO_RANGE and the like) don't change the values.
            _ => {}
        }
    }
    let (size, three_d) = size.ok_or("it has no LUT_3D_SIZE or LUT_1D_SIZE line")?;
    let want = if three_d { size * size * size } else { size };
    if data.len() != want {
        return Err(format!(
            "it should have {want} rows of values for its size, and has {}",
            data.len()
        ));
    }
    if (0..3).any(|c| max[c] <= min[c]) {
        return Err("its DOMAIN_MAX must be above its DOMAIN_MIN".into());
    }
    Ok(Cube {
        size,
        three_d,
        min,
        max,
        data,
    })
}

fn to3(v: &[f64]) -> [f64; 3] {
    [v[0], v[1], v[2]]
}

impl Cube {
    /// The LUT's output for an input, interpolated (trilinear for 3D).
    pub fn apply(&self, rgb: [f64; 3]) -> [f64; 3] {
        let n = self.size;
        let last = (n - 1) as f64;
        let pos: [f64; 3] = std::array::from_fn(|c| {
            ((rgb[c] - self.min[c]) / (self.max[c] - self.min[c]) * last).clamp(0.0, last)
        });
        if !self.three_d {
            return std::array::from_fn(|c| {
                let i = (pos[c].floor() as usize).min(n - 2);
                let t = pos[c] - i as f64;
                self.data[i][c] * (1.0 - t) + self.data[i + 1][c] * t
            });
        }
        let i: [usize; 3] = std::array::from_fn(|c| (pos[c].floor() as usize).min(n - 2));
        let t: [f64; 3] = std::array::from_fn(|c| pos[c] - i[c] as f64);
        let at = |r: usize, g: usize, b: usize| self.data[r + g * n + b * n * n];
        let mut out = [0.0; 3];
        for (dr, wr) in [(0, 1.0 - t[0]), (1, t[0])] {
            for (dg, wg) in [(0, 1.0 - t[1]), (1, t[1])] {
                for (db, wb) in [(0, 1.0 - t[2]), (1, t[2])] {
                    let w = wr * wg * wb;
                    if w == 0.0 {
                        continue;
                    }
                    let v = at(i[0] + dr, i[1] + dg, i[2] + db);
                    for c in 0..3 {
                        out[c] += v[c] * w;
                    }
                }
            }
        }
        out
    }
}

pub fn read_user_lut(path: &Path) -> Result<Cube> {
    let text = fs::read_to_string(path)
        .map_err(|e| invalid(format!("the LUT {} can't be read: {e}", path.display())))?;
    parse_cube(&text).map_err(|why| invalid(format!("{} isn't a .cube LUT: {why}", path.display())))
}

/// Where a grade's LUT file is: relative paths are inside the project folder.
pub fn user_lut_path(project: &Project, stored: &str) -> PathBuf {
    let p = PathBuf::from(stored);
    if p.is_absolute() {
        p
    } else {
        project.root.join(p)
    }
}

/// A monotone cubic curve through points (Fritsch–Carlson): it never
/// overshoots between them, so rising points give a rising curve.
#[derive(Debug, Clone)]
pub struct Spline {
    x: Vec<f64>,
    y: Vec<f64>,
    m: Vec<f64>,
}

impl Spline {
    /// From points 0 to 100 (input/output), with 0/0 and 100/100 added
    /// unless a point is on that end. `None` for a straight line.
    pub fn new(points: &Points) -> Option<Spline> {
        if points.is_empty() {
            return None;
        }
        let mut p: Vec<(f64, f64)> = points.iter().map(|[a, b]| (a / 100.0, b / 100.0)).collect();
        if !p.iter().any(|q| q.0 <= 0.0) {
            p.push((0.0, 0.0));
        }
        if !p.iter().any(|q| q.0 >= 1.0) {
            p.push((1.0, 1.0));
        }
        p.sort_by(|a, b| a.0.total_cmp(&b.0));
        p.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9);
        let x: Vec<f64> = p.iter().map(|q| q.0).collect();
        let y: Vec<f64> = p.iter().map(|q| q.1).collect();
        let n = x.len();
        let d: Vec<f64> = (0..n - 1)
            .map(|k| (y[k + 1] - y[k]) / (x[k + 1] - x[k]))
            .collect();
        let mut m = vec![0.0; n];
        m[0] = d[0];
        m[n - 1] = d[n - 2];
        for k in 1..n - 1 {
            m[k] = if d[k - 1] * d[k] <= 0.0 {
                0.0
            } else {
                (d[k - 1] + d[k]) / 2.0
            };
        }
        for k in 0..n - 1 {
            if d[k] == 0.0 {
                m[k] = 0.0;
                m[k + 1] = 0.0;
                continue;
            }
            let (a, b) = (m[k] / d[k], m[k + 1] / d[k]);
            let s = a * a + b * b;
            if s > 9.0 {
                let t = 3.0 / s.sqrt();
                m[k] = t * a * d[k];
                m[k + 1] = t * b * d[k];
            }
        }
        Some(Spline { x, y, m })
    }

    /// The curve at `v` (held flat outside its first and last points).
    pub fn eval(&self, v: f64) -> f64 {
        let n = self.x.len();
        let v = v.clamp(self.x[0], self.x[n - 1]);
        let k = (0..n - 1).find(|&k| v <= self.x[k + 1]).unwrap_or(n - 2);
        let h = self.x[k + 1] - self.x[k];
        let t = (v - self.x[k]) / h;
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * self.y[k]
            + (t3 - 2.0 * t2 + t) * h * self.m[k]
            + (-2.0 * t3 + 3.0 * t2) * self.y[k + 1]
            + (t3 - t2) * h * self.m[k + 1]
    }
}

fn luma(c: [f64; 3]) -> f64 {
    LUMA[0] * c[0] + LUMA[1] * c[1] + LUMA[2] * c[2]
}

fn mix(a: [f64; 3], b: [f64; 3], w: f64) -> [f64; 3] {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * w)
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 1 between `lo` and `hi`, easing to 0 at `lo_out` and `hi_out`.
fn plateau(x: f64, (lo_out, lo): (f64, f64), (hi, hi_out): (f64, f64)) -> f64 {
    smoothstep(lo_out, lo, x) * (1.0 - smoothstep(hi, hi_out, x))
}

/// HSV hue (degrees, 0 to 360) and saturation (0 to 1) of a colour.
pub fn hue_sat(c: [f64; 3]) -> (f64, f64) {
    let c = c.map(|v| v.clamp(0.0, 1.0));
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    let d = mx - mn;
    if mx <= 0.0 || d <= 1e-9 {
        return (0.0, 0.0);
    }
    let h = if mx == c[0] {
        60.0 * ((c[1] - c[2]) / d)
    } else if mx == c[1] {
        60.0 * ((c[2] - c[0]) / d + 2.0)
    } else {
        60.0 * ((c[0] - c[1]) / d + 4.0)
    };
    (h.rem_euclid(360.0), d / mx)
}

/// How much of a colour is skin: 1 for typical skin hues (15° to 40°) and
/// saturations, easing to 0 away from them.
pub fn skin_weight(c: [f64; 3]) -> f64 {
    let (h, s) = hue_sat(c);
    let h = if h > 180.0 { h - 360.0 } else { h };
    let value = c[0].max(c[1]).max(c[2]);
    plateau(h, (0.0, 15.0), (40.0, 55.0))
        * plateau(s, (0.05, 0.15), (0.65, 0.85))
        * smoothstep(0.03, 0.12, value)
}

/// The Rec. 709 RGB direction of a push on a colour wheel (x towards blue,
/// y towards red), at no change in luma.
fn wheel_direction(w: &Wheel) -> [f64; 3] {
    let (cb, cr) = (w.x * 0.5, w.y * 0.5);
    [1.5748 * cr, -0.187_324 * cb - 0.468_124 * cr, 1.8556 * cb]
}

/// One set of tonal and colour corrections on the Rec. 709 signal: the
/// grade's own, or a look's.
#[derive(Debug, Clone, Default)]
struct Tone {
    contrast: f64,
    highlights: f64,
    shadows: f64,
    whites: f64,
    blacks: f64,
    saturation: f64,
    vibrance: f64,
    wheels: Wheels,
    /// Luma, red, green, blue.
    curves: [Option<Spline>; 4],
    hsl: Option<[HslShift; 8]>,
    /// Lifted blacks (0 to 1).
    fade: f64,
}

impl Tone {
    fn from_grade(g: &Grade) -> Tone {
        Tone {
            contrast: g.contrast,
            highlights: g.highlights,
            shadows: g.shadows,
            whites: g.whites,
            blacks: g.blacks,
            saturation: g.saturation,
            vibrance: g.vibrance,
            wheels: g.wheels.clone(),
            curves: [
                Spline::new(&g.curves.luma),
                Spline::new(&g.curves.red),
                Spline::new(&g.curves.green),
                Spline::new(&g.curves.blue),
            ],
            hsl: (!g.hsl.is_default()).then(|| g.hsl.all()),
            fade: 0.0,
        }
    }

    /// What skin protection leaves of it: its tone (contrast, tonal ranges,
    /// the luma curve, the wheels' brightness, fade) without its colour.
    fn protected(&self) -> Tone {
        let plain = |w: Wheel| Wheel {
            x: 0.0,
            y: 0.0,
            ..w
        };
        Tone {
            saturation: 0.0,
            vibrance: 0.0,
            hsl: None,
            curves: [self.curves[0].clone(), None, None, None],
            wheels: Wheels {
                shadows: plain(self.wheels.shadows),
                midtones: plain(self.wheels.midtones),
                highlights: plain(self.wheels.highlights),
            },
            ..self.clone()
        }
    }

    /// Apply to `c`; `key` is the colour as shot, which picks the HSL
    /// ranges (so a correction before them doesn't move a colour into
    /// another range).
    fn apply(&self, e: [f64; 3], key: [f64; 3]) -> [f64; 3] {
        let mut c = e;
        if self.contrast != 0.0 {
            let k = 2f64.powf(self.contrast / 100.0);
            c = c.map(|v| soft_contrast(v, k));
        }
        if self.highlights != 0.0 || self.shadows != 0.0 || self.whites != 0.0 || self.blacks != 0.0
        {
            let y = luma(c).clamp(0.0, 1.0);
            let d = 0.25 * self.blacks / 100.0 * (1.0 - y).powi(3)
                + 0.12 * self.shadows / 100.0 * 6.75 * y * (1.0 - y).powi(2)
                + 0.12 * self.highlights / 100.0 * 6.75 * y * y * (1.0 - y)
                + 0.25 * self.whites / 100.0 * y.powi(3);
            c = c.map(|v| v + d);
        }
        if self.saturation != 0.0 || self.vibrance != 0.0 {
            let y = luma(c);
            let (_, s) = hue_sat(c);
            let f = (1.0 + self.saturation / 100.0) * (1.0 + self.vibrance / 100.0 * (1.0 - s));
            c = c.map(|v| y + (v - y) * f.max(0.0));
        }
        c = wheels(&self.wheels, c);
        if let Some(master) = &self.curves[0] {
            c = c.map(|v| master.eval(v));
        }
        for (k, curve) in self.curves[1..].iter().enumerate() {
            if let Some(s) = curve {
                c[k] = s.eval(c[k]);
            }
        }
        if let Some(shifts) = &self.hsl {
            c = hsl(shifts, c, key);
        }
        if self.fade != 0.0 {
            c = fade(c, self.fade);
        }
        c
    }
}

/// Contrast `k` (1 changes nothing) around the pivot, eased at both ends:
/// black stays black and white stays white, so more contrast never clips
/// and less never greys them.
fn soft_contrast(v: f64, k: f64) -> f64 {
    if !(0.0..=1.0).contains(&v) {
        v
    } else if v <= PIVOT {
        PIVOT * (v / PIVOT).powf(k)
    } else {
        1.0 - (1.0 - PIVOT) * ((1.0 - v) / (1.0 - PIVOT)).powf(k)
    }
}

fn wheels(w: &Wheels, mut c: [f64; 3]) -> [f64; 3] {
    if !w.shadows.is_default() {
        let d = wheel_direction(&w.shadows);
        c = std::array::from_fn(|i| {
            let lift = 0.2 * d[i] + 0.15 * w.shadows.l;
            c[i] + lift * (1.0 - c[i])
        });
    }
    if !w.midtones.is_default() {
        let d = wheel_direction(&w.midtones);
        c = std::array::from_fn(|i| {
            let g = (1.0 + 0.4 * d[i] + 0.4 * w.midtones.l).max(0.2);
            c[i].signum() * c[i].abs().powf(1.0 / g)
        });
    }
    if !w.highlights.is_default() {
        let d = wheel_direction(&w.highlights);
        c = std::array::from_fn(|i| c[i] * (1.0 + 0.4 * d[i] + 0.4 * w.highlights.l).max(0.0));
    }
    c
}

/// A colour turned by `dh` degrees around grey, its colourfulness times
/// `f` and its luma moved by `dy`.
fn turn(c: [f64; 3], dh: f64, f: f64, dy: f64) -> [f64; 3] {
    let y = luma(c);
    let cb = (c[2] - y) / 1.8556;
    let cr = (c[0] - y) / 1.5748;
    let (sin, cos) = dh.to_radians().sin_cos();
    let f = f.max(0.0);
    let (cb, cr) = ((cb * cos - cr * sin) * f, (cb * sin + cr * cos) * f);
    let y = y + dy;
    let r = y + 1.5748 * cr;
    let b = y + 1.8556 * cb;
    let g = (y - LUMA[0] * r - LUMA[2] * b) / LUMA[1];
    [r, g, b]
}

/// Hue, saturation and luminance by colour range. `key`'s hue picks the
/// ranges: each colour belongs to the two ranges whose centres it lies
/// between, weighted by a cosine, so neighbouring ranges blend smoothly;
/// greys aren't touched.
fn hsl(shifts: &[HslShift; 8], c: [f64; 3], key: [f64; 3]) -> [f64; 3] {
    let (h, s) = hue_sat(key);
    let weight = smoothstep(0.02, 0.15, s);
    if weight <= 0.0 {
        return c;
    }
    let n = RANGES.len();
    let k = (0..n).rev().find(|&k| h >= RANGES[k].1).unwrap_or(0);
    let (a, b) = (RANGES[k].1, if k + 1 < n { RANGES[k + 1].1 } else { 360.0 });
    let t = (h - a) / (b - a);
    let wa = 0.5 * (1.0 + (std::f64::consts::PI * t).cos());
    let (sa, sb) = (shifts[k], shifts[(k + 1) % n]);
    let dh = (sa.h * wa + sb.h * (1.0 - wa)) * weight;
    let ds = (sa.s * wa + sb.s * (1.0 - wa)) / 100.0 * weight;
    let dl = (sa.l * wa + sb.l * (1.0 - wa)) / 100.0 * weight;
    turn(c, dh, 1.0 + ds, 0.25 * dl)
}

/// Lifted blacks: black rises to `f * 0.12`, white stays.
fn fade(c: [f64; 3], f: f64) -> [f64; 3] {
    let lift = 0.12 * f;
    c.map(|v| lift + v * (1.0 - lift))
}

/// Strong colours darker (`d` 0 to 1): grey keeps its brightness, a fully
/// saturated colour loses up to 30%.
fn density(c: [f64; 3], d: f64) -> [f64; 3] {
    let (_, s) = hue_sat(c);
    let k = 1.0 - 0.3 * d * s;
    c.map(|v| v * k)
}

/// A skin change on a colour: exposure in linear light, then hue and
/// saturation.
fn skin_change(skin: &SkinTone, c: [f64; 3]) -> [f64; 3] {
    let gain = 2f64.powf(skin.exposure);
    let c = c.map(|v| oetf709(inverse_oetf709(v) * gain));
    turn(c, -skin.hue, 1.0 + skin.saturation / 100.0, 0.0)
}

/// Exposure and white balance as gains on linear light: grey keeps its
/// brightness under white balance alone.
fn gains(g: &Grade) -> [f64; 3] {
    let t = g.temperature / 100.0;
    let tint = g.tint / 100.0;
    let wb = [
        2f64.powf(0.3 * t),
        2f64.powf(-0.3 * tint),
        2f64.powf(-0.3 * t),
    ];
    let k = luma(wb);
    let exposure = 2f64.powf(g.exposure);
    wb.map(|w| w / k * exposure)
}

/// A look as a set of corrections. Each keeps black and white where they
/// are (film and muted lift black on purpose) and leaves room at the top,
/// so none clips a picture that didn't clip.
fn look(name: &str) -> Option<Tone> {
    let mut t = Tone::default();
    let wheel = |x: f64, y: f64, l: f64| Wheel { x, y, l };
    match name {
        "natural" => {
            t.contrast = 8.0;
            t.vibrance = 12.0;
        }
        // Warm and cool turn the midtones only (a gamma per channel), so
        // white stays white and black stays black.
        "warm" => {
            t.wheels.midtones = wheel(-0.2, 0.12, 0.0);
            t.saturation = 4.0;
        }
        "cool" => {
            t.wheels.midtones = wheel(0.2, -0.1, 0.0);
        }
        "punchy" => {
            t.contrast = 25.0;
            t.saturation = 12.0;
            t.vibrance = 10.0;
        }
        "muted" => {
            t.contrast = -10.0;
            t.saturation = -35.0;
            t.fade = 0.1;
        }
        "film" => {
            t.contrast = 12.0;
            t.saturation = -12.0;
            t.highlights = -15.0;
            t.fade = 0.08;
            // Teal shadows, warm highlights; the highlights' gain is
            // lowered so no channel goes past white.
            t.wheels.shadows = wheel(0.12, -0.12, 0.0);
            let warm = wheel(-0.08, 0.08, 0.0);
            let top = wheel_direction(&warm).into_iter().fold(0.0, f64::max);
            t.wheels.highlights = wheel(warm.x, warm.y, -top);
        }
        _ => return None,
    }
    Some(t)
}

#[derive(Debug, Clone)]
pub struct Pipeline {
    input: InputTransform,
    /// The user's LUT, and whether it's a camera LUT (in place of the
    /// colour space transform) rather than a creative one.
    user: Option<Cube>,
    camera: bool,
    /// Exposure and white balance as gains on linear light; None when they
    /// change nothing.
    gains: Option<[f64; 3]>,
    /// Exposure alone, for skin protection (which keeps white balance off
    /// skin as the grade's other colour changes are).
    exposure: f64,
    main: Tone,
    look: Option<Tone>,
    look_strength: f64,
    /// Skin protection: the main tone and look without their colour.
    protected: Option<(Tone, Option<Tone>)>,
    skin: Option<SkinTone>,
    density: f64,
    fade: f64,
    intensity: f64,
    rolloff: bool,
}

impl Pipeline {
    pub fn new(g: &Grade, user: Option<Cube>) -> Pipeline {
        let main = Tone::from_grade(g);
        let look = look(&g.look);
        let gains = gains(g);
        Pipeline {
            input: InputTransform::new(
                ColorSpace::parse(&g.color_space).unwrap_or(ColorSpace::Rec709),
            ),
            camera: user.is_some() && g.lut_input == "camera",
            user,
            gains: (gains != [1.0; 3]).then_some(gains),
            exposure: 2f64.powf(g.exposure),
            protected: g
                .skin_protect
                .then(|| (main.protected(), look.as_ref().map(Tone::protected))),
            main,
            look,
            look_strength: (g.look_strength / 100.0).clamp(0.0, 1.0),
            skin: (!g.skin.is_default()).then_some(g.skin),
            density: g.density / 100.0,
            fade: g.fade / 100.0,
            intensity: (g.intensity / 100.0).clamp(0.0, 1.0),
            rolloff: g.rolloff,
        }
    }

    /// Linear light from the footage (times `gain`) as a Rec. 709 signal:
    /// through the colour space transform, or the camera LUT.
    fn signal(&self, linear: [f64; 3], gain: [f64; 3]) -> [f64; 3] {
        let l: [f64; 3] = std::array::from_fn(|i| linear[i] * gain[i]);
        match (&self.user, self.camera) {
            (Some(cube), true) => cube.apply(self.input.reencode(l)),
            _ => self.input.encode(l, gain.into_iter().fold(1.0, f64::max)),
        }
    }

    /// The output (Rec. 709, 0 to 1) for an input RGB value of the footage.
    pub fn eval(&self, rgb: [f64; 3]) -> [f64; 3] {
        let linear = self.input.decode(rgb);
        // As shot: what intensity mixes back to, and what picks skin and
        // the HSL ranges.
        let base = if self.input.is_rec709() && !self.camera {
            rgb
        } else {
            self.signal(linear, [1.0; 3])
        };
        let x = match self.gains {
            Some(g) => self.signal(linear, g),
            None => base,
        };
        let creative = self.user.as_ref().filter(|_| !self.camera);
        let mut out = self.main.apply(x, base);
        if let Some(cube) = creative {
            out = cube.apply(out);
        }
        if let Some(look) = &self.look {
            out = mix(out, look.apply(out, out), self.look_strength);
        }
        let skin = if self.protected.is_some() || self.skin.is_some() {
            skin_weight(base)
        } else {
            0.0
        };
        if skin > 0.0 {
            if let Some((main, look)) = &self.protected {
                let e = self.exposure;
                let mut p = main.apply(self.signal(linear, [e, e, e]), base);
                if let Some(look) = look {
                    p = mix(p, look.apply(p, p), self.look_strength);
                }
                out = mix(out, p, skin);
            }
            if let Some(change) = &self.skin {
                out = mix(out, skin_change(change, out), skin);
            }
        }
        if self.density > 0.0 {
            out = density(out, self.density);
        }
        if self.fade != 0.0 {
            out = fade(out, self.fade);
        }
        if self.intensity < 1.0 {
            out = mix(base, out, self.intensity);
        }
        if self.rolloff {
            out = out.map(|v| ease_to_white(v, ROLLOFF_PEAK));
        }
        // `+ 0.0` turns -0 into 0, so it prints the same.
        out.map(|v| v.clamp(0.0, 1.0) + 0.0)
    }
}

/// With roll-off, the brightest graded value that still lands on white.
const ROLLOFF_PEAK: f64 = 1.25;

pub fn cube_text(p: &Pipeline, size: usize) -> String {
    let n = size.max(2);
    let last = (n - 1) as f64;
    let mut text = format!(
        "TITLE \"DenkoCut grade\"\nLUT_3D_SIZE {n}\nDOMAIN_MIN 0.0 0.0 0.0\nDOMAIN_MAX 1.0 1.0 1.0\n"
    );
    text.reserve(n * n * n * 27);
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                let [x, y, z] = p.eval([r as f64 / last, g as f64 / last, b as f64 / last]);
                text.push_str(&format!("{x:.6} {y:.6} {z:.6}\n"));
            }
        }
    }
    text
}

#[derive(Debug, Clone)]
pub struct LutFile {
    pub path: PathBuf,
    /// Its file name in `.denkocut/cache/luts/`.
    pub name: String,
    pub size: usize,
}

pub fn pipeline(project: &Project, g: &Grade) -> Result<Pipeline> {
    let user = match &g.lut {
        Some(stored) => {
            let path = user_lut_path(project, stored);
            if !path.is_file() {
                return Err(not_found(format!(
                    "the grade's LUT {} is missing. Put it back, or take it off with `grade --lut none`.",
                    path.display()
                )));
            }
            Some(read_user_lut(&path)?)
        }
        None => None,
    };
    Ok(Pipeline::new(g, user))
}

/// Make (or find) the LUT file of a grade. With `write` false nothing is
/// written: only its name is worked out (for dry runs).
pub fn lut_file(project: &Project, g: &Grade, size: usize, write: bool) -> Result<LutFile> {
    let text = cube_text(&pipeline(project, g)?, size);
    let digest = Sha256::digest(text.as_bytes());
    let hash: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    let name = format!("{hash}.cube");
    let dir = project.dir.join("cache").join("luts");
    let path = dir.join(&name);
    if write && !path.is_file() {
        fs::create_dir_all(&dir)?;
        // Through a temporary name, so a half-written LUT is never used.
        let temp = dir.join(format!("{hash}.part"));
        fs::write(&temp, &text)?;
        fs::rename(&temp, &path)?;
    }
    Ok(LutFile { path, name, size })
}

/// The grade a clip's picture gets: as given, except that HDR footage
/// (its file says HLG or PQ) is read as HDR and tone-mapped when the grade
/// doesn't say how it was recorded, so an HDR phone clip never exports
/// washed out.
pub fn for_media(project: &Project, media_id: &str, g: &Grade) -> Grade {
    let hdr = project.media(media_id).ok().and_then(|m| m.info.hdr());
    with_hdr(g, hdr)
}

/// [`for_media`] for a picture whose HDR space (`hdr`) is known.
pub fn with_hdr(g: &Grade, hdr: Option<&str>) -> Grade {
    let mut g = g.clone();
    if let Some(space) = hdr {
        if g.color_space == "rec709" && g.lut_input != "camera" {
            g.color_space = space.to_string();
        }
    }
    g
}

/// Whether a grade changes colours (anything besides vignette, sharpening
/// and grain).
pub fn has_colour(g: &Grade) -> bool {
    let colour_only = Grade {
        vignette: Default::default(),
        sharpen: 0.0,
        grain: 0.0,
        denoise: 0.0,
        clarity: 0.0,
        ..g.clone()
    };
    !colour_only.is_default()
}

/// A path for a filter option: forward slashes, escaped for the option
/// parser and then for the filter graph, so drive letters, spaces, commas
/// and quotes survive.
pub fn filter_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let escape = |s: &str, special: &[char]| -> String {
        let mut out = String::new();
        for ch in s.chars() {
            if special.contains(&ch) || ch == '\\' {
                out.push('\\');
            }
            out.push(ch);
        }
        out
    };
    escape(&escape(&path, &[':', '\'']), &['\'', '[', ']', ',', ';'])
}

/// The filters that apply a LUT (`file` as given to the filter), each
/// starting with a comma: to RGB as Rec. 709, the LUT (tetrahedral), and
/// back. `alpha` keeps a placed picture's transparency.
pub fn lut_filters(file: &str, alpha: bool) -> String {
    let (rgb, yuv) = if alpha {
        ("gbrap", "yuva420p")
    } else {
        ("gbrp", "yuv420p")
    };
    format!(
        ",scale=in_color_matrix=bt709:in_range=tv,format={rgb},lut3d=file={}:interp=tetrahedral,scale=out_color_matrix=bt709:out_range=tv,format={yuv}",
        filter_path(file)
    )
}

/// Noise reduction, starting with a comma (empty without it): first, on
/// the picture as recorded, so the grade doesn't lift its noise first.
/// `hqdn3d`'s own defaults are its strength at 50.
pub fn denoise_filter(g: &Grade) -> String {
    if g.denoise <= 0.0 {
        return String::new();
    }
    let k = g.denoise.clamp(0.0, 100.0) / 50.0;
    format!(
        ",hqdn3d={:.2}:{:.2}:{:.2}:{:.2}",
        4.0 * k,
        3.0 * k,
        6.0 * k,
        4.5 * k
    )
}

/// Clarity, vignette, sharpening and grain, each starting with a comma
/// (empty when the grade has none). `mask` is the vignette's mask file as the filter
/// should open it (from [`vignette_file`]); `tag` keeps its pad labels apart
/// from any other vignette in the same filter graph; `alpha` keeps a placed
/// picture's transparency.
pub fn spatial_filters(g: &Grade, mask: Option<&str>, tag: &str, alpha: bool) -> String {
    let mut out = String::new();
    if g.clarity > 0.0 {
        // A wide unsharp mask on luma: local contrast, not edges.
        out.push_str(&format!(
            ",unsharp=lx=23:ly=23:la={:.3}:cx=5:cy=5:ca=0",
            clarity_amount(g)
        ));
    }
    if let Some(mask) = mask {
        // The mask (black, more opaque towards the edges) is scaled to the
        // frame (`scale` with a reference input, FFmpeg 7.1 and later) and
        // laid over it; `overlay` holds its one frame to the end. A looped
        // mask (or `scale2ref`) ends a render of several pieces early.
        let l = |name: &str| format!("[vg{tag}{name}]");
        let laid = format!(
            "movie=filename={},format=yuva420p{m};{m}{r}scale=rw:rh{s};{c}{s}overlay=format=yuv420",
            filter_path(mask),
            m = l("m"),
            r = l("r"),
            s = l("s"),
            c = l("c"),
        );
        if alpha {
            // Overlaying would make the edges of a transparent picture
            // opaque, so its own alpha goes back on afterwards.
            out.push_str(&format!(
                ",split=3{c}{r}{k};{k}alphaextract{a};{laid}{o};{o}{a}alphamerge",
                c = l("c"),
                r = l("r"),
                k = l("k"),
                a = l("a"),
                o = l("o"),
            ));
        } else {
            out.push_str(&format!(",split{}{};{laid}", l("c"), l("r")));
        }
    }
    if g.sharpen > 0.0 {
        out.push_str(&format!(
            ",unsharp=lx=5:ly=5:la={:.3}:cx=5:cy=5:ca=0",
            sharpen_amount(g)
        ));
    }
    if g.grain > 0.0 {
        out.push_str(&format!(
            ",noise=c0s={}:c0f=t:all_seed=123457",
            grain_strength(g)
        ));
    }
    out
}

/// Width of a vignette mask in pixels; FFmpeg stretches it to the frame.
const MASK_WIDTH: usize = 320;

/// How much a vignette darkens a point, 0 (not at all) to 1 (black): `x`
/// and `y` from -1 to 1 across the picture, `aspect` its height over its
/// width. The middle is left alone and only the edges darken: `feather`
/// sets where the darkening starts (0, near the corners, to 100, from the
/// centre), `roundness` its shape (0 follows the picture's, 100 is a
/// circle) and `amount` how dark the corners get. The preview draws the
/// same (grade-gl.ts).
pub fn vignette_at(g: &Grade, x: f64, y: f64, aspect: f64) -> f64 {
    let v = g.vignette;
    let frame = x.hypot(y) / std::f64::consts::SQRT_2;
    let round = x.hypot(y * aspect) / 1f64.hypot(aspect);
    let d = frame + (round - frame) * v.roundness.clamp(0.0, 100.0) / 100.0;
    let start = 0.8 - 0.8 * v.feather.clamp(0.0, 100.0) / 100.0;
    let t = ((d - start) / (1.0 - start)).clamp(0.0, 1.0);
    v.amount.clamp(0.0, 100.0) / 100.0 * t * t * (3.0 - 2.0 * t)
}

/// Make (or find) the vignette mask of a grade for a picture `aspect` high
/// over its width: a grey-and-alpha PAM in `.denkocut/cache/luts/`, named
/// by its contents. `None` when the grade has no vignette. With `write`
/// false nothing is written (for dry runs).
pub fn vignette_file(
    project: &Project,
    g: &Grade,
    aspect: f64,
    write: bool,
) -> Result<Option<PathBuf>> {
    if g.vignette.amount <= 0.0 {
        return Ok(None);
    }
    let aspect = aspect.clamp(0.1, 10.0);
    let (w, h) = (
        MASK_WIDTH,
        ((MASK_WIDTH as f64 * aspect).round() as usize).max(2),
    );
    let mut bytes = format!(
        "P7
WIDTH {w}
HEIGHT {h}
DEPTH 2
MAXVAL 255
TUPLTYPE GRAYSCALE_ALPHA
ENDHDR
"
    )
    .into_bytes();
    for row in 0..h {
        let y = (row as f64 + 0.5) / h as f64 * 2.0 - 1.0;
        for col in 0..w {
            let x = (col as f64 + 0.5) / w as f64 * 2.0 - 1.0;
            let dark = (vignette_at(g, x, y, aspect) * 255.0).round() as u8;
            bytes.extend_from_slice(&[0, dark]);
        }
    }
    Ok(Some(keep_mask(project, &bytes, write)?))
}

fn keep_mask(project: &Project, bytes: &[u8], write: bool) -> Result<PathBuf> {
    let digest = Sha256::digest(bytes);
    let hash: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    let dir = project.dir.join("cache").join("luts");
    let path = dir.join(format!("{hash}.pam"));
    if write && !path.is_file() {
        fs::create_dir_all(&dir)?;
        let temp = dir.join(format!("{hash}.pam.part"));
        fs::write(&temp, bytes)?;
        fs::rename(&temp, &path)?;
    }
    Ok(path)
}

/// The grade without its face and background exposure: what a piece gets
/// where no face was found, and what a placed picture gets.
pub fn without_face(g: &Grade) -> Grade {
    Grade {
        face_exposure: 0.0,
        background_exposure: 0.0,
        ..g.clone()
    }
}

/// The two grades a face mask blends, outside the face and inside it: the
/// grade with its background or face exposure added to its exposure. None
/// when it has neither.
pub fn face_grades(g: &Grade) -> Option<(Grade, Grade)> {
    if g.face_exposure == 0.0 && g.background_exposure == 0.0 {
        return None;
    }
    let plain = without_face(g);
    let with = |stops: f64| Grade {
        exposure: plain.exposure + stops,
        ..plain.clone()
    };
    Some((with(g.background_exposure), with(g.face_exposure)))
}

/// How much of the face's exposure a point gets, 0 (the background's) to
/// 1: all of it inside a soft oval over the face box, centred a little
/// below the box's middle so the chin is in, easing out over about the
/// face's size again. `x`, `y` and the face are fractions of the picture.
/// The preview draws the same (grade-gl.ts).
pub fn face_weight(face: &Face, x: f64, y: f64) -> f64 {
    let (cx, cy) = (face.x + face.w / 2.0, face.y + face.h * 0.55);
    let (rx, ry) = ((face.w * 0.75).max(1e-3), (face.h * 0.8).max(1e-3));
    let d = ((x - cx) / rx).hypot((y - cy) / ry);
    1.0 - smoothstep(0.75, 1.6, d)
}

/// Make (or find) the face mask of a picture `aspect` high over its width:
/// white where the face's exposure applies, an RGB PAM (so FFmpeg reads
/// it as RGB, untouched by any range conversion) in `.denkocut/cache/luts/`.
pub fn face_mask_file(project: &Project, face: &Face, aspect: f64, write: bool) -> Result<PathBuf> {
    let aspect = aspect.clamp(0.1, 10.0);
    let (w, h) = (
        MASK_WIDTH,
        ((MASK_WIDTH as f64 * aspect).round() as usize).max(2),
    );
    let mut bytes = format!(
        "P7
WIDTH {w}
HEIGHT {h}
DEPTH 3
MAXVAL 255
TUPLTYPE RGB
ENDHDR
"
    )
    .into_bytes();
    for row in 0..h {
        let y = (row as f64 + 0.5) / h as f64;
        for col in 0..w {
            let x = (col as f64 + 0.5) / w as f64;
            let v = (face_weight(face, x, y) * 255.0).round() as u8;
            bytes.extend_from_slice(&[v, v, v]);
        }
    }
    keep_mask(project, &bytes, write)
}

/// The colour step of a grade with a face mask, starting with a comma: the
/// picture through the background's LUT and the face's (`background`,
/// `face`), blended by the mask (`mask`, stretched to the frame as the
/// vignette's is), each file as the filter should open it. `tag` keeps its
/// pad labels apart from any other in the same graph.
pub fn face_lut_filters(background: &str, face: &str, mask: &str, tag: &str) -> String {
    let l = |name: &str| format!("[fc{tag}{name}]");
    format!(
        ",scale=in_color_matrix=bt709:in_range=tv,format=gbrp,split=3{a}{b}{r};{a}lut3d=file={}:interp=tetrahedral{ag};{b}lut3d=file={}:interp=tetrahedral{bg};movie=filename={},format=gbrp{m};{m}{r}scale=rw:rh,format=gbrp{ms};{ag}{bg}{ms}maskedmerge,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p",
        filter_path(background),
        filter_path(face),
        filter_path(mask),
        a = l("a"),
        b = l("b"),
        r = l("r"),
        ag = l("A"),
        bg = l("B"),
        m = l("m"),
        ms = l("M"),
    )
}

/// The colour step of a grade (its noise reduction first): a LUT, or with
/// a face (fractions of the graded picture, `aspect` high over its width)
/// and face or background exposure, two LUTs blended by the face mask.
/// `place` turns a written file into the path the filter opens.
fn colour_filters(
    project: &Project,
    g: &Grade,
    face: Option<(&Face, f64)>,
    tag: &str,
    write: bool,
    place: &dyn Fn(&Path) -> String,
) -> Result<String> {
    let mut filters = denoise_filter(g);
    if let (Some((outside, inside)), Some((face, aspect))) = (face_grades(g), face) {
        let a = lut_file(project, &outside, DEFAULT_SIZE, write)?;
        let b = lut_file(project, &inside, DEFAULT_SIZE, write)?;
        let mask = face_mask_file(project, face, aspect, write)?;
        filters.push_str(&face_lut_filters(
            &place(&a.path),
            &place(&b.path),
            &place(&mask),
            tag,
        ));
        return Ok(filters);
    }
    let g = without_face(g);
    if has_colour(&g) {
        let file = lut_file(project, &g, DEFAULT_SIZE, write)?;
        filters.push_str(&lut_filters(&place(&file.path), false));
    }
    Ok(filters)
}

/// `unsharp`'s luma amount for a grade's sharpening.
pub fn sharpen_amount(g: &Grade) -> f64 {
    g.sharpen.clamp(0.0, 100.0) / 100.0 * 1.5
}

/// `unsharp`'s wide luma amount (0 to 0.8) for a grade's clarity.
pub fn clarity_amount(g: &Grade) -> f64 {
    g.clarity.clamp(0.0, 100.0) / 100.0 * 0.8
}

/// `noise`'s luma strength (0 to 30) for a grade's grain.
pub fn grain_strength(g: &Grade) -> u32 {
    ((g.grain.clamp(0.0, 100.0) * 0.3).round() as u32).max(1)
}

/// What `lut` reports of the effects that aren't in the LUT, with the
/// FFmpeg filters the export runs after it (the vignette's mask written).
pub fn spatial_json(project: &Project, g: &Grade, aspect: f64) -> Result<serde_json::Value> {
    let mask = vignette_file(project, g, aspect, true)?.map(|p| p.display().to_string());
    Ok(serde_json::json!({
        "vignette": {
            "amount": g.vignette.amount,
            "feather": g.vignette.feather,
            "roundness": g.vignette.roundness,
        },
        "sharpen": g.sharpen,
        "grain": g.grain,
        "denoise": g.denoise,
        "clarity": g.clarity,
        "filters": spatial_filters(g, mask.as_deref(), "", false).trim_start_matches(','),
        "before": denoise_filter(g).trim_start_matches(','),
    }))
}

/// A media file's picture height over width, as it plays (probe's size is
/// already turned when it's recorded on its side).
pub fn media_aspect(project: &Project, media_id: &str) -> Option<f64> {
    let info = &project.media(media_id).ok()?.info;
    let (w, h) = (info.width? as f64, info.height? as f64);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    Some(h / w)
}

/// In a letterboxed (`fit`) render, a clip with a graded piece is padded
/// after its pieces are graded, so the black bars stay black.
pub fn attach(
    project: &Project,
    segs: &[TimelineSegment],
    layers: &mut crate::render::Layers,
    fit: &str,
    size: (u32, u32),
    write: bool,
) -> Result<()> {
    let frame_aspect = size.1 as f64 / size.0.max(1) as f64;
    let mut grades: Vec<String> = Vec::new();
    let mut any = false;
    for (i, fx) in layers.effects.iter().enumerate() {
        let g = &match segs.get(i) {
            Some(s) => for_media(project, &s.media_id, &fx.grade),
            None => fx.grade.clone(),
        };
        let mut filters = String::new();
        if !g.is_default() {
            any = true;
            let aspect = match (fit, segs.get(i)) {
                ("fit", Some(s)) => media_aspect(project, &s.media_id).unwrap_or(frame_aspect),
                _ => frame_aspect,
            };
            let face = match (layers.faces.get(i).copied().flatten(), segs.get(i)) {
                (Some(f), Some(s)) => Some(graded_face(project, &s.media_id, &f, fit, size)),
                _ => None,
            };
            // FFmpeg runs inside renders/.
            filters.push_str(&colour_filters(
                project,
                g,
                face.as_ref().map(|f| (f, aspect)),
                &format!("s{i}"),
                write,
                &|p: &Path| renders_path(p),
            )?);
            let mask = vignette_file(project, g, aspect, write)?.map(|p| renders_path(&p));
            filters.push_str(&spatial_filters(
                g,
                mask.as_deref(),
                &format!("s{i}"),
                false,
            ));
        }
        grades.push(filters);
    }
    let mut pictures: Vec<String> = Vec::new();
    for (k, l) in layers.pictures.iter().enumerate() {
        let g = &without_face(&with_hdr(&l.effects.grade, l.hdr));
        let mut filters = String::new();
        if !g.is_default() {
            filters.push_str(&denoise_filter(g));
            if has_colour(g) {
                let file = lut_file(project, g, DEFAULT_SIZE, write)?;
                filters.push_str(&lut_filters(&format!("../cache/luts/{}", file.name), true));
            }
            let mask = vignette_file(project, g, frame_aspect, write)?.map(|p| renders_path(&p));
            filters.push_str(&spatial_filters(g, mask.as_deref(), &format!("p{k}"), true));
        }
        pictures.push(filters);
    }
    if pictures.iter().any(|f| !f.is_empty()) {
        layers.picture_grades = pictures;
    }
    if !any {
        return Ok(());
    }
    if fit != "fill" {
        let (_, pad) = crate::render::scale_parts(fit, size);
        let mut late: Vec<String> = Vec::new();
        for (s, f) in segs.iter().zip(&grades) {
            if !f.is_empty() && !late.contains(&s.media_id) {
                late.push(s.media_id.clone());
            }
        }
        for (s, f) in segs.iter().zip(grades.iter_mut()) {
            if late.contains(&s.media_id) {
                f.push_str(&pad);
            }
        }
        layers.unpadded = late;
    }
    layers.grades = grades;
    Ok(())
}

/// Where a piece's main face (fractions of its picture) is in the picture
/// its grade sees: the picture itself when letterboxed (graded before its
/// bars), the crop framed on the face when it fills the frame.
fn graded_face(
    project: &Project,
    media_id: &str,
    face: &Face,
    fit: &str,
    size: (u32, u32),
) -> Face {
    let picture = project
        .media(media_id)
        .ok()
        .and_then(|m| Some((m.info.width?, m.info.height?)));
    match picture {
        Some(p) if fit == "fill" => crate::faces::in_frame(face, p, size, "fill"),
        _ => *face,
    }
}

/// A file in `.denkocut/cache/luts/` as FFmpeg finds it from renders/,
/// where it runs.
fn renders_path(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    format!("../cache/luts/{name}")
}

/// The FFmpeg filters that grade a clip's frame at a moment of its
/// footage (its LUT written, the path absolute), with no leading comma;
/// `None` when it has no grade there. For tools that grade single frames
/// (scopes, match) outside a render.
pub fn frame_filters(
    project: &Project,
    edit: &Edit,
    media_id: &str,
    time: f64,
) -> Result<Option<String>> {
    let g = for_media(
        project,
        media_id,
        &crate::grade::grade_at(edit, media_id, time),
    );
    let face =
        crate::faces::cached(project, media_id).and_then(|f| f.main_face(time - 0.5, time + 0.5));
    grade_filters(
        project,
        &g,
        media_aspect(project, media_id).unwrap_or(9.0 / 16.0),
        face.as_ref(),
    )
}

/// The FFmpeg filters of a grade (LUT and mask paths absolute), no
/// leading comma; `face` (fractions of the picture) places its face and
/// background exposure. Its pad labels start `[vg` and `[fc`: a graph that
/// holds several of these makes them unique.
pub fn grade_filters(
    project: &Project,
    g: &Grade,
    aspect: f64,
    face: Option<&Face>,
) -> Result<Option<String>> {
    if g.is_default() {
        return Ok(None);
    }
    let mut filters = colour_filters(
        project,
        g,
        face.map(|f| (f, aspect)),
        "",
        true,
        &|p: &Path| p.display().to_string(),
    )?;
    let mask = vignette_file(project, g, aspect, true)?.map(|p| p.display().to_string());
    filters.push_str(&spatial_filters(g, mask.as_deref(), "", false));
    Ok(Some(filters.trim_start_matches(',').to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grade::{CurveSet, GradeChange, HslSet, Vignette};

    fn grade(change: GradeChange) -> Grade {
        let mut g = Grade::default();
        change.apply_to(&mut g);
        g
    }

    fn eval(g: &Grade, rgb: [f64; 3]) -> [f64; 3] {
        Pipeline::new(g, None).eval(rgb)
    }

    fn grid(n: usize) -> impl Iterator<Item = [f64; 3]> {
        let last = (n - 1) as f64;
        (0..n * n * n).map(move |k| {
            [
                (k % n) as f64 / last,
                (k / n % n) as f64 / last,
                (k / n / n) as f64 / last,
            ]
        })
    }

    #[test]
    fn an_identity_grade_makes_an_identity_lut() {
        let text = cube_text(&Pipeline::new(&Grade::default(), None), 17);
        let cube = parse_cube(&text).unwrap();
        assert_eq!((cube.size, cube.three_d), (17, true));
        for (v, out) in grid(17).zip(&cube.data) {
            for c in 0..3 {
                assert!((v[c] - out[c]).abs() <= 1.0 / 1023.0, "{v:?} -> {out:?}");
            }
        }
        assert!(text.starts_with("TITLE \"DenkoCut grade\"\nLUT_3D_SIZE 17\nDOMAIN_MIN 0.0 0.0 0.0\nDOMAIN_MAX 1.0 1.0 1.0\n0.000000 0.000000 0.000000\n0.062500 0.000000 0.000000\n"));
        let g = grade(GradeChange {
            look: Some("film".into()),
            ..Default::default()
        });
        assert_eq!(
            cube_text(&Pipeline::new(&g, None), 9),
            cube_text(&Pipeline::new(&g, None), 9)
        );
    }

    #[test]
    fn one_stop_more_exposure_doubles_linear_light() {
        let g = grade(GradeChange {
            exposure: Some(1.0),
            ..Default::default()
        });
        for v in [0.05, 0.2, 0.409, 0.6] {
            let out = eval(&g, [v; 3]);
            let ratio = inverse_oetf709(out[0]) / inverse_oetf709(v);
            assert!((ratio - 2.0).abs() < 1e-9, "{v}: {ratio}");
        }
    }

    #[test]
    fn intensity_zero_is_the_identity_and_half_is_between() {
        let strong = GradeChange {
            look: Some("punchy".into()),
            saturation: Some(50.0),
            exposure: Some(1.0),
            ..Default::default()
        };
        let off = grade(GradeChange {
            intensity: Some(0.0),
            ..strong.clone()
        });
        let full = grade(strong.clone());
        let half = grade(GradeChange {
            intensity: Some(50.0),
            ..strong
        });
        for v in grid(5) {
            let out = eval(&off, v);
            assert!(
                (0..3).all(|c| (out[c] - v[c]).abs() < 1e-12),
                "{v:?} -> {out:?}"
            );
            let (f, h) = (eval(&full, v), eval(&half, v));
            for c in 0..3 {
                if f[c] > 0.0 && f[c] < 1.0 {
                    assert!((h[c] - (v[c] + f[c]) / 2.0).abs() < 1e-9);
                }
            }
        }
    }

    #[test]
    fn warmer_raises_red_and_lowers_blue_on_grey() {
        let g = grade(GradeChange {
            temperature: Some(50.0),
            ..Default::default()
        });
        let [r, gr, b] = eval(&g, [0.5; 3]);
        assert!(r - b > 0.05, "{r} {gr} {b}");
    }

    #[test]
    fn curves_are_monotone_and_pass_through_their_points() {
        let points = vec![
            [10.0, 2.0],
            [25.0, 30.0],
            [50.0, 52.0],
            [75.0, 90.0],
            [90.0, 91.0],
        ];
        let s = Spline::new(&points).unwrap();
        let mut prev = -1.0;
        for k in 0..=1000 {
            let y = s.eval(k as f64 / 1000.0);
            assert!(y >= prev - 1e-12, "falls at {k}");
            assert!((-1e-9..=1.0 + 1e-9).contains(&y));
            prev = y;
        }
        for [x, y] in &points {
            assert!((s.eval(x / 100.0) - y / 100.0).abs() < 1e-12);
        }
        assert!((s.eval(0.0)).abs() < 1e-12 && (s.eval(1.0) - 1.0).abs() < 1e-12);
        assert!(Spline::new(&Vec::new()).is_none());
        let g = grade(GradeChange {
            curves: vec![CurveSet {
                channel: "luma".into(),
                points: vec![[50.0, 60.0]],
            }],
            ..Default::default()
        });
        let out = eval(&g, [0.5; 3]);
        assert!(out.iter().all(|v| (v - 0.6).abs() < 1e-9), "{out:?}");
    }

    #[test]
    fn skin_protection_keeps_skin_while_saturation_moves_blue() {
        let skin = [0.8, 0.6, 0.5];
        let blue = [0.2, 0.3, 0.8];
        assert_eq!(skin_weight(skin), 1.0);
        assert_eq!(skin_weight(blue), 0.0);
        let g = grade(GradeChange {
            saturation: Some(60.0),
            skin_protect: Some(true),
            ..Default::default()
        });
        let s = eval(&g, skin);
        assert!((0..3).all(|c| (s[c] - skin[c]).abs() < 1e-12), "{s:?}");
        let b = eval(&g, blue);
        assert!(b[2] - b[0] > blue[2] - blue[0] + 0.1, "{b:?}");
        let unprotected = grade(GradeChange {
            saturation: Some(60.0),
            ..Default::default()
        });
        assert!((eval(&unprotected, skin)[0] - skin[0]).abs() > 0.02);
    }

    #[test]
    fn hsl_moves_only_its_range_and_leaves_grey() {
        let g = grade(GradeChange {
            hsl: vec![crate::grade::HslSet {
                range: "blues".into(),
                shift: HslShift {
                    h: 0.0,
                    s: -100.0,
                    l: 0.0,
                },
            }],
            ..Default::default()
        });
        let blue = eval(&g, [0.2, 0.2, 0.8]);
        let (_, s) = hue_sat(blue);
        assert!(s < 0.05, "{blue:?}");
        let red = [0.8, 0.2, 0.2];
        assert_eq!(eval(&g, red), red);
        assert_eq!(eval(&g, [0.4; 3]), [0.4; 3]);
    }

    #[test]
    fn a_user_lut_is_applied_after_the_input_transform() {
        // A 2-point LUT that inverts.
        let text =
            "TITLE \"x\"\nLUT_3D_SIZE 2\n1 1 1\n0 1 1\n1 0 1\n0 0 1\n1 1 0\n0 1 0\n1 0 0\n0 0 0\n";
        let cube = parse_cube(text).unwrap();
        let p = Pipeline::new(&Grade::default(), Some(cube));
        let out = p.eval([0.25, 0.5, 0.75]);
        assert!(
            (out[0] - 0.75).abs() < 1e-9 && (out[2] - 0.25).abs() < 1e-9,
            "{out:?}"
        );
        assert!(parse_cube("LUT_3D_SIZE 2\n0 0 0\n")
            .unwrap_err()
            .contains("8 rows"));
        assert!(parse_cube("0 0 0\n").unwrap_err().contains("LUT_3D_SIZE"));
        assert!(parse_cube("LUT_3D_SIZE 2\n0 0 x\n")
            .unwrap_err()
            .contains("line 2"));
        let one = parse_cube("LUT_1D_SIZE 2\n0 0 0\n0.5 0.5 0.5\n").unwrap();
        assert_eq!(one.apply([1.0, 0.5, 0.0]), [0.5, 0.25, 0.0]);
    }

    #[test]
    fn log_footage_is_brought_to_rec709() {
        let g = grade(GradeChange {
            color_space: Some("slog3".into()),
            ..Default::default()
        });
        let grey = crate::colorspace::slog3_encode(0.18);
        let out = eval(&g, [grey; 3]);
        assert!(
            out.iter().all(|v| (v - oetf709(0.18)).abs() < 1e-6),
            "{out:?}"
        );
    }

    #[test]
    fn paths_are_escaped_for_filters() {
        assert_eq!(
            filter_path("../cache/luts/ab.cube"),
            "../cache/luts/ab.cube"
        );
        assert_eq!(
            filter_path(r"D:\My Videos\a.cube"),
            r"D\\:/My Videos/a.cube"
        );
        assert_eq!(filter_path("a,b'c"), r"a\,b\\\'c");
    }

    #[test]
    fn spatial_effects_become_ffmpeg_filters() {
        let g = grade(GradeChange {
            vignette: Some(Vignette {
                amount: 50.0,
                feather: 50.0,
                roundness: 100.0,
            }),
            sharpen: Some(40.0),
            grain: Some(20.0),
            ..Default::default()
        });
        assert!(!has_colour(&g));
        assert_eq!(
            spatial_filters(&g, Some("../cache/luts/v.pam"), "s3", false),
            ",split[vgs3c][vgs3r];movie=filename=../cache/luts/v.pam,format=yuva420p[vgs3m];[vgs3m][vgs3r]scale=rw:rh[vgs3s];[vgs3c][vgs3s]overlay=format=yuv420,unsharp=lx=5:ly=5:la=0.600:cx=5:cy=5:ca=0,noise=c0s=6:c0f=t:all_seed=123457"
        );
        assert!(spatial_filters(&g, Some("v.pam"), "p0", true)
            .starts_with(",split=3[vgp0c][vgp0r][vgp0k];[vgp0k]alphaextract[vgp0a];movie="));
        assert_eq!(spatial_filters(&Grade::default(), None, "s0", false), "");
    }

    #[test]
    fn a_vignette_darkens_only_the_edges() {
        let vignette = |amount, feather, roundness| {
            grade(GradeChange {
                vignette: Some(Vignette {
                    amount,
                    feather,
                    roundness,
                }),
                ..Default::default()
            })
        };
        let g = vignette(40.0, 50.0, 50.0);
        assert_eq!(vignette_at(&g, 0.0, 0.0, 0.5625), 0.0);
        assert_eq!(vignette_at(&g, 0.3, 0.3, 0.5625), 0.0);
        assert!((vignette_at(&g, 1.0, 1.0, 0.5625) - 0.4).abs() < 1e-9);
        let soft = vignette(40.0, 100.0, 50.0);
        let hard = vignette(40.0, 0.0, 50.0);
        assert!(vignette_at(&soft, 0.5, 0.5, 0.5625) > vignette_at(&g, 0.5, 0.5, 0.5625));
        assert_eq!(vignette_at(&hard, 0.7, 0.7, 0.5625), 0.0);
        let frame = vignette(40.0, 50.0, 0.0);
        let round = vignette(40.0, 50.0, 100.0);
        assert_eq!(
            vignette_at(&frame, 1.0, 0.0, 0.5625),
            vignette_at(&frame, 0.0, 1.0, 0.5625)
        );
        assert!(vignette_at(&round, 1.0, 0.0, 0.5625) > vignette_at(&round, 0.0, 1.0, 0.5625));
    }

    fn luma_of(c: [f64; 3]) -> f64 {
        luma(c)
    }

    #[test]
    fn exposure_works_on_log_light_before_its_highlights_roll_off() {
        use crate::colorspace::slog3_encode;
        // Two bright highlights, both past what SDR shows: rolled off as
        // shot, they almost meet near white.
        let (a, b) = (slog3_encode(1.5), slog3_encode(3.0));
        let log = |exposure: f64| {
            grade(GradeChange {
                color_space: Some("slog3".into()),
                exposure: Some(exposure),
                ..Default::default()
            })
        };
        let shot = log(0.0);
        let (sa, sb) = (eval(&shot, [a; 3])[0], eval(&shot, [b; 3])[0]);
        assert!(sb - sa < 0.08, "{sa} {sb}");
        let down = log(-2.0);
        let (da, db) = (eval(&down, [a; 3])[0], eval(&down, [b; 3])[0]);
        assert!(db - da > 0.15, "{da} {db}");
        assert!(db < 0.97, "{db}");
    }

    #[test]
    fn brighter_exposure_eases_into_white_instead_of_clipping() {
        let g = grade(GradeChange {
            exposure: Some(1.0),
            ..Default::default()
        });
        let out: Vec<f64> = [0.7, 0.8, 0.9, 1.0]
            .iter()
            .map(|&v| eval(&g, [v; 3])[0])
            .collect();
        assert!(out.windows(2).all(|w| w[1] > w[0] + 0.002), "{out:?}");
        assert!((out[3] - 1.0).abs() < 1e-6, "{out:?}");
        let down = grade(GradeChange {
            exposure: Some(-1.0),
            ..Default::default()
        });
        assert!(eval(&down, [1.0; 3])[0] < 0.8);
    }

    #[test]
    fn contrast_keeps_black_and_white_and_never_clips() {
        for c in [-100.0, -40.0, 40.0, 100.0] {
            let g = grade(GradeChange {
                contrast: Some(c),
                ..Default::default()
            });
            let ramp: Vec<f64> = (0..=20)
                .map(|k| eval(&g, [k as f64 / 20.0; 3])[0])
                .collect();
            assert!(
                ramp[0].abs() < 1e-9 && (ramp[20] - 1.0).abs() < 1e-9,
                "{c}: {ramp:?}"
            );
            assert!(ramp.windows(2).all(|w| w[1] > w[0]), "{c}: {ramp:?}");
        }
    }

    #[test]
    fn looks_never_clip_and_warm_and_cool_leave_black_and_white() {
        for name in ["natural", "warm", "cool", "punchy", "muted", "film"] {
            let g = grade(GradeChange {
                look: Some(name.into()),
                ..Default::default()
            });
            let p = Pipeline::new(&g, None);
            let ramp: Vec<[f64; 3]> = (0..=20).map(|k| p.eval([k as f64 / 20.0; 3])).collect();
            let y: Vec<f64> = ramp.iter().map(|&c| luma_of(c)).collect();
            assert!(y.windows(2).all(|w| w[1] > w[0]), "{name}: {y:?}");
            assert!(
                ramp[19].iter().all(|&v| v < 0.995),
                "{name}: {:?}",
                ramp[19]
            );
            if name != "muted" && name != "film" {
                assert!(ramp[0].iter().all(|&v| v < 1e-6), "{name}: {:?}", ramp[0]);
            }
            if name != "film" && name != "muted" {
                assert!(
                    ramp[20].iter().all(|&v| v > 0.999),
                    "{name}: {:?}",
                    ramp[20]
                );
            }
        }
        let warm = grade(GradeChange {
            look: Some("warm".into()),
            ..Default::default()
        });
        let mid = eval(&warm, [0.45; 3]);
        assert!(mid[0] > 0.46 && mid[2] < 0.44, "{mid:?}");
    }

    #[test]
    fn the_look_comes_after_correction_at_its_strength() {
        let with = |strength: f64| {
            grade(GradeChange {
                look: Some("punchy".into()),
                look_strength: Some(strength),
                ..Default::default()
            })
        };
        let x = [0.3, 0.5, 0.6];
        assert_eq!(eval(&with(0.0), x), eval(&Grade::default(), x));
        let full = eval(&with(100.0), x);
        let half = eval(&with(50.0), x);
        for c in 0..3 {
            assert!(((x[c] + full[c]) / 2.0 - half[c]).abs() < 1e-9);
        }
    }

    #[test]
    fn skin_protection_keeps_skin_out_of_the_look_and_the_lut() {
        let skin = [0.78, 0.55, 0.42];
        let sky = [0.3, 0.5, 0.85];
        // A creative LUT that swaps the channels round: red from blue, green
        // from red, blue from green.
        let text = "LUT_3D_SIZE 2\n0 0 0\n0 1 0\n0 0 1\n0 1 1\n1 0 0\n1 1 0\n1 0 1\n1 1 1\n";
        let g = |protect: bool| {
            grade(GradeChange {
                look: Some("cool".into()),
                skin_protect: Some(protect),
                exposure: Some(0.3),
                ..Default::default()
            })
        };
        let open = Pipeline::new(&g(false), Some(parse_cube(text).unwrap()));
        let kept = Pipeline::new(&g(true), Some(parse_cube(text).unwrap()));
        let (a, b) = (open.eval(skin), kept.eval(skin));
        let (ha, _) = hue_sat(a);
        let (hb, _) = hue_sat(b);
        let (h0, _) = hue_sat(skin);
        assert!(
            (hb - h0).abs() < 3.0 && (ha - h0).abs() > 3.0,
            "{h0} {ha} {hb}"
        );
        assert!(luma_of(b) > luma_of(skin) + 0.03, "{b:?}");
        assert_eq!(open.eval(sky), kept.eval(sky));
    }

    #[test]
    fn skin_changes_touch_skin_alone() {
        let g = grade(GradeChange {
            skin: Some(SkinTone {
                exposure: 0.5,
                saturation: -20.0,
                hue: 5.0,
            }),
            ..Default::default()
        });
        let skin = [0.78, 0.55, 0.42];
        let out = eval(&g, skin);
        assert!(luma_of(out) > luma_of(skin) + 0.05, "{out:?}");
        assert!(hue_sat(out).1 < hue_sat(skin).1, "{out:?}");
        for other in [[0.2, 0.4, 0.8], [0.5; 3], [0.2, 0.7, 0.3]] {
            assert_eq!(eval(&g, other), other);
        }
    }

    #[test]
    fn density_darkens_strong_colours_and_leaves_grey() {
        let g = grade(GradeChange {
            density: Some(100.0),
            ..Default::default()
        });
        assert_eq!(eval(&g, [0.5; 3]), [0.5; 3]);
        let red = eval(&g, [0.9, 0.2, 0.2]);
        assert!(red[0] < 0.7 && red[0] > 0.6, "{red:?}");
        assert!(hue_sat(red).0.abs() < 1e-6);
    }

    #[test]
    fn rolloff_eases_graded_highlights_into_white() {
        let g = |rolloff: bool| {
            grade(GradeChange {
                whites: Some(60.0),
                rolloff: Some(rolloff),
                ..Default::default()
            })
        };
        let at = |g: &Grade, v: f64| eval(g, [v; 3])[0];
        assert_eq!(at(&g(false), 0.95), 1.0);
        let soft = g(true);
        assert!(at(&soft, 0.9) < at(&soft, 0.95) && at(&soft, 0.95) < 1.0);
        assert!(at(&soft, 0.3) == at(&g(false), 0.3));
    }

    #[test]
    fn a_camera_lut_gets_log_light_after_exposure() {
        use crate::colorspace::slog3_encode;
        // A "camera LUT": S-Log3 to Rec. 709 by our own transform.
        let to709 = InputTransform::new(ColorSpace::SLog3);
        let n = 33;
        let last = (n - 1) as f64;
        let data: Vec<[f64; 3]> = (0..n * n * n)
            .map(|k| {
                to709.apply([
                    (k % n) as f64 / last,
                    (k / n % n) as f64 / last,
                    (k / n / n) as f64 / last,
                ])
            })
            .collect();
        let cube = Cube {
            size: n,
            three_d: true,
            min: [0.0; 3],
            max: [1.0; 3],
            data,
        };
        let g = |exposure: f64| {
            grade(GradeChange {
                color_space: Some("slog3".into()),
                lut_input: Some("camera".into()),
                exposure: Some(exposure),
                ..Default::default()
            })
        };
        let builtin = |exposure: f64| {
            grade(GradeChange {
                color_space: Some("slog3".into()),
                exposure: Some(exposure),
                ..Default::default()
            })
        };
        for (e, lin) in [(0.0, 0.18), (-1.0, 0.18), (1.0, 0.09), (-2.0, 2.0)] {
            let x = [slog3_encode(lin); 3];
            let cam = Pipeline::new(&g(e), Some(cube.clone())).eval(x);
            let ours = eval(&builtin(e), x);
            assert!(
                (cam[0] - ours[0]).abs() < 0.01,
                "{e} {lin}: {cam:?} {ours:?}"
            );
        }
    }

    #[test]
    fn hsl_picks_its_range_from_the_colour_as_shot() {
        // Warm white balance would turn this yellow-green towards orange;
        // the yellows range still owns it.
        let g = grade(GradeChange {
            temperature: Some(80.0),
            hsl: vec![HslSet {
                range: "greens".into(),
                shift: HslShift {
                    h: 0.0,
                    s: -100.0,
                    l: 0.0,
                },
            }],
            ..Default::default()
        });
        let green = [0.3, 0.6, 0.25];
        let out = eval(&g, green);
        assert!(hue_sat(out).1 < 0.1, "{out:?}");
    }

    #[test]
    fn hdr_footage_is_tone_mapped_unless_the_grade_says_otherwise() {
        let plain = Grade::default();
        assert_eq!(with_hdr(&plain, Some("hlg")).color_space, "hlg");
        assert!(with_hdr(&plain, None).is_default());
        let log = grade(GradeChange {
            color_space: Some("slog3".into()),
            ..Default::default()
        });
        assert_eq!(with_hdr(&log, Some("pq")).color_space, "slog3");
    }

    #[test]
    fn denoise_runs_first_and_clarity_with_the_other_spatial_filters() {
        let g = grade(GradeChange {
            denoise: Some(50.0),
            clarity: Some(50.0),
            ..Default::default()
        });
        assert_eq!(denoise_filter(&g), ",hqdn3d=4.00:3.00:6.00:4.50");
        assert!(spatial_filters(&g, None, "", false).starts_with(",unsharp=lx=23:ly=23:la=0.400"));
        assert!(!has_colour(&g) && g.has_spatial());
        assert_eq!(denoise_filter(&Grade::default()), "");
    }

    #[test]
    fn face_and_background_exposure_blend_two_grades_by_a_soft_oval() {
        let face = Face {
            x: 0.4,
            y: 0.2,
            w: 0.2,
            h: 0.3,
            score: 0.9,
        };
        assert_eq!(face_weight(&face, 0.5, 0.365), 1.0);
        assert_eq!(face_weight(&face, 0.05, 0.9), 0.0);
        let edge = face_weight(&face, 0.5 + 0.15 * 1.2, 0.365);
        assert!(edge > 0.0 && edge < 1.0, "{edge}");

        let g = grade(GradeChange {
            exposure: Some(0.5),
            face_exposure: Some(0.3),
            background_exposure: Some(-0.5),
            ..Default::default()
        });
        let (outside, inside) = face_grades(&g).expect("both");
        assert_eq!((outside.exposure, inside.exposure), (0.0, 0.8));
        assert_eq!(outside.face_exposure + inside.background_exposure, 0.0);
        assert!(face_grades(&without_face(&g)).is_none());
        let f = face_lut_filters("bg.cube", "face.cube", "m.pam", "s3");
        assert!(f.contains("[fcs3a]lut3d=file=bg.cube"), "{f}");
        assert!(f.contains("[fcs3b]lut3d=file=face.cube"), "{f}");
        assert!(f.contains("[fcs3A][fcs3B][fcs3M]maskedmerge"), "{f}");
        assert!(f.ends_with("format=yuv420p"), "{f}");
    }
}
