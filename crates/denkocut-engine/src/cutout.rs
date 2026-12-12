//! The graphic's frames lose their alpha wherever the person is, found with
//! MediaPipe's selfie segmentation (Apache-2.0) run with tract. Nothing
//! leaves the computer and no mask is kept.
//!
//! Not followed: a speed ramp (the piece's own speed is used), and pictures
//! placed over the main video.

use std::io::Read;
use std::path::PathBuf;
use std::process::Stdio;

use sha2::{Digest, Sha256};
use tract_onnx::prelude::*;

use crate::error::{failed, tool_missing, Error, Result};
use crate::layout::Resolved;
use crate::model::{Edit, TimelineSegment};
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, last_lines};

/// Changes when the cut changes, so old renders aren't reused.
const RECIPE: &str = "cutout-2";
/// The model's input and output are this many pixels square.
const SIDE: usize = 256;
/// How much of the last frame's mask each frame keeps, against flicker.
const STEADY: f32 = 0.4;
/// The fitted mask's long side, in pixels: the model's square is too coarse for a shoulder or an ear.
const GUIDE: usize = 640;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Cut {
    /// The export's frame, in pixels.
    frame: (f64, f64),
    runs: Vec<Run>,
    /// For each frame of the graphic, where its picture comes from; `None`
    /// where the graphic isn't shown or nothing plays under it.
    frames: Vec<Option<Shown>>,
    /// A white outline round the person and a soft shadow behind them.
    pub outline: bool,
}

/// Frames read in one go from one piece of the main video.
#[derive(Debug, Clone, PartialEq)]
struct Run {
    file: PathBuf,
    fingerprint: String,
    /// The first frame's moment in the file, and the seconds between frames.
    start: f64,
    step: f64,
    count: usize,
    /// The picture's size, in pixels.
    picture: (f64, f64),
    /// The part of the picture read (fractions of it: left, top, right,
    /// bottom): all the frame can show of it.
    area: [f64; 4],
}

#[derive(Debug, Clone, PartialEq)]
struct Shown {
    run: usize,
    /// Which of the run's frames.
    k: usize,
    at: Framing,
}

/// How a picture lands in the frame: scaled by `k` with its top left at
/// `left, top` (pixels of the frame), then moved by the piece's transform.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Framing {
    picture: (f64, f64),
    k: f64,
    left: f64,
    top: f64,
    x: f64,
    y: f64,
    scale: f64,
    rotation: f64,
}

impl Framing {
    /// The picture's point (fractions of it) under the frame's pixel
    /// `(px, py)`, the transform undone (piece_filters::look).
    fn source(&self, (w, h): (f64, f64), (px, py): (f64, f64)) -> (f64, f64) {
        let dx = px - w / 2.0 - self.x * w / 100.0;
        let dy = py - h / 2.0 - self.y * h / 100.0;
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        let s = (self.scale / 100.0).max(1e-6);
        let (a, b) = ((dx * cos + dy * sin) / s, (dy * cos - dx * sin) / s);
        let (fx, fy) = (w / 2.0 + a, h / 2.0 + b);
        (
            (fx - self.left) / (self.picture.0 * self.k),
            (fy - self.top) / (self.picture.1 * self.k),
        )
    }
}

impl Cut {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn plan(
        p: &Project,
        edit: &Edit,
        segs: &[TimelineSegment],
        r: &Resolved,
        fps: u32,
        frames: u64,
        frame: (u32, u32),
        fit: &str,
    ) -> Option<Cut> {
        let (w, h) = (frame.0 as f64, frame.1 as f64);
        let step = 1.0 / fps as f64;
        let mut faces: std::collections::HashMap<String, Option<crate::faces::Faces>> =
            std::collections::HashMap::new();
        let mut face_of = |s: &TimelineSegment| {
            faces
                .entry(s.media_id.clone())
                .or_insert_with(|| crate::faces::cached(p, &s.media_id))
                .as_ref()
                .and_then(|f| f.main_face(s.src_start, s.src_end))
                .map(|f| f.centre())
        };
        // A fill export frames a clip on its face when any of its pieces
        // has one (render.rs, `reframed`).
        let reframed: Vec<String> = segs
            .iter()
            .filter(|s| fit == "fill" && face_of(s).is_some())
            .map(|s| s.media_id.clone())
            .collect();
        let mut runs: Vec<Run> = Vec::new();
        let mut run_of_seg: Vec<Option<usize>> = vec![None; segs.len()];
        let mut out: Vec<Option<Shown>> = Vec::new();
        for i in 0..frames {
            let at = r.out_start + i as f64 * step - r.placed.src_in;
            let n = segs
                .iter()
                .position(|s| at >= s.out_start - 1e-6 && at < s.out_end);
            let (Some(n), true) = (n, at < r.out_end) else {
                out.push(None);
                continue;
            };
            let s = &segs[n];
            let Ok(item) = p.media(&s.media_id) else {
                out.push(None);
                continue;
            };
            let (Some(pw), Some(ph)) = (item.info.width, item.info.height) else {
                out.push(None);
                continue;
            };
            let (pw, ph) = (pw as f64, ph as f64);
            let fx = crate::piece::piece_effects(edit, s);
            let offset = (at - s.out_start).max(0.0);
            let t = crate::piece::transform_at(&fx, offset);
            let (k, left, top) = if fit == "fill" {
                let k = (w / pw).max(h / ph);
                let (sw, sh) = (pw * k, ph * k);
                if reframed.contains(&s.media_id) {
                    let (cx, cy) = face_of(s).unwrap_or((0.5, 0.5));
                    (
                        k,
                        -(cx * sw - w / 2.0).clamp(0.0, (sw - w).max(0.0)),
                        -(cy * sh - h * 0.4).clamp(0.0, (sh - h).max(0.0)),
                    )
                } else {
                    (k, (w - sw) / 2.0, (h - sh) / 2.0)
                }
            } else {
                let k = (w / pw).min(h / ph);
                (k, (w - pw * k) / 2.0, (h - ph * k) / 2.0)
            };
            let framing = Framing {
                picture: (pw, ph),
                k,
                left,
                top,
                x: t.x,
                y: t.y,
                scale: t.scale,
                rotation: t.rotation,
            };
            let corners =
                [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|c| framing.source((w, h), c));
            let shows = [
                corners
                    .iter()
                    .map(|c| c.0)
                    .fold(f64::MAX, f64::min)
                    .clamp(0.0, 1.0),
                corners
                    .iter()
                    .map(|c| c.1)
                    .fold(f64::MAX, f64::min)
                    .clamp(0.0, 1.0),
                corners
                    .iter()
                    .map(|c| c.0)
                    .fold(f64::MIN, f64::max)
                    .clamp(0.0, 1.0),
                corners
                    .iter()
                    .map(|c| c.1)
                    .fold(f64::MIN, f64::max)
                    .clamp(0.0, 1.0),
            ];
            if shows[2] - shows[0] < 1e-3 || shows[3] - shows[1] < 1e-3 {
                out.push(None);
                continue;
            }
            let src = if s.freeze {
                s.src_start
            } else {
                crate::piece::source_at_offset(s, offset, fx.playback.reverse)
            };
            let index = *run_of_seg[n].get_or_insert_with(|| {
                runs.push(Run {
                    file: p.media_path(item),
                    fingerprint: item.fingerprint.clone(),
                    start: src,
                    step: if s.freeze { 0.0 } else { step * s.speed },
                    count: 0,
                    picture: (pw, ph),
                    area: shows,
                });
                runs.len() - 1
            });
            let run = &mut runs[index];
            run.area = [
                run.area[0].min(shows[0]),
                run.area[1].min(shows[1]),
                run.area[2].max(shows[2]),
                run.area[3].max(shows[3]),
            ];
            // Played backwards, its frames are read forwards from the last.
            if run.step > 0.0 && src < run.start {
                let more = ((run.start - src) / run.step).round() as usize;
                for f in out.iter_mut().flatten().filter(|f| f.run == index) {
                    f.k += more;
                }
                run.start = src;
                run.count += more;
            }
            let k = if run.step > 0.0 {
                ((src - run.start) / run.step).round().max(0.0) as usize
            } else {
                0
            };
            run.count = run.count.max(k + 1);
            out.push(Some(Shown {
                run: index,
                k,
                at: framing,
            }));
        }
        if out.iter().all(Option::is_none) {
            return None;
        }
        Some(Cut {
            frame: (w, h),
            runs,
            frames: out,
            outline: false,
        })
    }

    /// The cut of frame `i` alone (a still): only its picture is read.
    pub(crate) fn only(&self, i: usize) -> Cut {
        let mut frames = vec![None; self.frames.len()];
        let mut runs = Vec::new();
        if let Some(Some(f)) = self.frames.get(i) {
            if let Some(run) = self.runs.get(f.run) {
                runs.push(Run {
                    start: run.start + f.k as f64 * run.step,
                    count: 1,
                    ..run.clone()
                });
                frames[i] = Some(Shown {
                    run: 0,
                    k: 0,
                    at: f.at,
                });
            }
        }
        Cut {
            frame: self.frame,
            runs,
            frames,
            outline: self.outline,
        }
    }

    /// Names the footage and framing, for the graphic's render key.
    pub(crate) fn key(&self) -> String {
        let mut text = format!("{RECIPE}\n{:?} {}\n", self.frame, self.outline);
        for r in &self.runs {
            text.push_str(&format!(
                "{} {:.4} {:.6} {} {:?}\n",
                r.fingerprint, r.start, r.step, r.count, r.area
            ));
        }
        for f in &self.frames {
            text.push_str(&format!("{f:?}\n"));
        }
        Sha256::digest(text.as_bytes())
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    pub(crate) fn masks(&self, tools: &Tools) -> Result<Masks> {
        let model = Segmenter::load(tools.cutout_model()?)?;
        let mut runs = Vec::new();
        for run in &self.runs {
            runs.push(read_run(tools, run, &model, self.outline)?);
        }
        Ok(Masks { runs })
    }

    /// Cut the person out of frame `i` of the graphic (RGBA, straight
    /// alpha, `size` pixels): its alpha falls to nothing where they are.
    pub(crate) fn apply(&self, masks: &Masks, i: usize, (gw, gh): (u32, u32), rgba: &mut [u8]) {
        let Some(Some(shown)) = self.frames.get(i) else {
            return;
        };
        let (Some(run), Some(found)) = (self.runs.get(shown.run), masks.runs.get(shown.run)) else {
            return;
        };
        let Some(mask) = found.get(shown.k.min(found.len().saturating_sub(1))) else {
            return;
        };
        let (w, h) = self.frame;
        let (sx, sy) = (w / gw as f64, h / gh as f64);
        let [x0, y0, x1, y1] = run.area;
        // The outline's width and the shadow's reach, in fractions of the
        // mask: pixels at 1080 lines, through the picture's size on screen.
        let f = &shown.at;
        let shown_k = f.k * f.scale / 100.0;
        let across = |px: f64| px * h / 1080.0 / (f.picture.0 * shown_k * (x1 - x0)).max(1.0);
        let down = |px: f64| px * h / 1080.0 / (f.picture.1 * shown_k * (y1 - y0)).max(1.0);
        let (rim_x, rim_y) = (across(7.0), down(7.0));
        let (drop_x, drop_y) = (across(18.0), down(24.0));
        for (n, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if px[3] == 0 {
                continue;
            }
            let (gx, gy) = (
                (n % gw as usize) as f64 + 0.5,
                (n / gw as usize) as f64 + 0.5,
            );
            let (u, v) = shown.at.source((w, h), (gx * sx, gy * sy));
            let (mx, my) = ((u - x0) / (x1 - x0), (v - y0) / (y1 - y0));
            // An outlined person is either there or not: where the model is
            // half sure (dark clothes against a dark sofa), the shot and the
            // outline would show as haze.
            let firm = |p: f32| {
                if self.outline {
                    ((p - 0.5) * 6.0 + 0.5).clamp(0.0, 1.0)
                } else {
                    p
                }
            };
            let person = firm(sample(mask, mx, my));
            // Not past the picture's edges: where the shot ends, the person is
            // cut by the frame, not outlined.
            let inside = (0.0..=1.0).contains(&mx) && (0.0..=1.0).contains(&my);
            if self.outline && inside && person < 1.0 {
                let shadow = [
                    (-0.5, -0.5),
                    (0.5, -0.5),
                    (-0.5, 0.5),
                    (0.5, 0.5),
                    (0.0, 0.0),
                ]
                .iter()
                .map(|(a, b)| sample(mask, mx - drop_x * (1.0 + a), my - drop_y * (1.0 + b)))
                .sum::<f32>()
                    / 5.0;
                let rim = RING
                    .iter()
                    .map(|(a, b)| sample(mask, mx + rim_x * a, my + rim_y * b))
                    .fold(0.0f32, f32::max);
                let rim = firm(rim);
                for c in &mut px[..3] {
                    let dark = *c as f32 * (1.0 - 0.35 * shadow);
                    *c = (dark + (255.0 - dark) * rim).round() as u8;
                }
            }
            px[3] = (px[3] as f32 * (1.0 - person)).round() as u8;
        }
    }
}

/// Each point of a `SIDE`-square mask takes the `pick` of its 5 by 5
/// neighbours (min: thinner, max: thicker).
fn spread(mask: &[u8], pick: fn(u8, u8) -> u8) -> Vec<u8> {
    let near = |i: usize, d: isize| (i as isize + d).clamp(0, SIDE as isize - 1) as usize;
    let mut rows = vec![0u8; mask.len()];
    for y in 0..SIDE {
        for x in 0..SIDE {
            rows[y * SIDE + x] = (-2..=2)
                .map(|d| mask[y * SIDE + near(x, d)])
                .reduce(pick)
                .unwrap_or(0);
        }
    }
    let mut out = vec![0u8; mask.len()];
    for y in 0..SIDE {
        for x in 0..SIDE {
            out[y * SIDE + x] = (-2..=2)
                .map(|d| rows[near(y, d) * SIDE + x])
                .reduce(pick)
                .unwrap_or(0);
        }
    }
    out
}

/// A `SIDE`-square mask with only its largest shape (points over half
/// sure, joined side to side) and the soft edge round it.
fn largest(mask: &[u8]) -> Vec<u8> {
    let mut shape = vec![0usize; mask.len()];
    let mut sizes = vec![0usize];
    for start in 0..mask.len() {
        if mask[start] < 128 || shape[start] != 0 {
            continue;
        }
        let id = sizes.len();
        let mut stack = vec![start];
        shape[start] = id;
        let mut size = 0;
        while let Some(i) = stack.pop() {
            size += 1;
            let (x, y) = (i % SIDE, i / SIDE);
            let near = [
                (x > 0).then(|| i - 1),
                (x + 1 < SIDE).then(|| i + 1),
                (y > 0).then(|| i - SIDE),
                (y + 1 < SIDE).then(|| i + SIDE),
            ];
            for j in near.into_iter().flatten() {
                if mask[j] >= 128 && shape[j] == 0 {
                    shape[j] = id;
                    stack.push(j);
                }
            }
        }
        sizes.push(size);
    }
    let Some(keep) = (1..sizes.len()).max_by_key(|&i| sizes[i]) else {
        return mask.to_vec();
    };
    // Its soft edge stays: points under half sure are kept where they
    // touch it.
    let grown = spread(
        &shape
            .iter()
            .map(|&s| if s == keep { 255 } else { 0 })
            .collect::<Vec<u8>>(),
        u8::max,
    );
    mask.iter()
        .zip(&shape)
        .zip(&grown)
        .map(|((&m, &s), &g)| if s == keep || (s == 0 && g > 0) { m } else { 0 })
        .collect()
}

const RING: [(f64, f64); 8] = [
    (1.0, 0.0),
    (0.707, 0.707),
    (0.0, 1.0),
    (-0.707, 0.707),
    (-1.0, 0.0),
    (-0.707, -0.707),
    (0.0, -1.0),
    (0.707, -0.707),
];

pub(crate) struct Masks {
    runs: Vec<Vec<Mask>>,
}

pub(crate) struct Mask {
    w: usize,
    h: usize,
    data: Vec<u8>,
}

/// How much of a person is at `(x, y)` (fractions of the mask), 0 outside
/// it; bilinear, and firmed up so the edge is clean.
fn sample(mask: &Mask, x: f64, y: f64) -> f32 {
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) || mask.w == 0 || mask.h == 0 {
        return 0.0;
    }
    let (fx, fy) = (
        (x * mask.w as f64 - 0.5).clamp(0.0, (mask.w - 1) as f64),
        (y * mask.h as f64 - 0.5).clamp(0.0, (mask.h - 1) as f64),
    );
    let (ix, iy) = (fx as usize, fy as usize);
    let (jx, jy) = ((ix + 1).min(mask.w - 1), (iy + 1).min(mask.h - 1));
    let (ax, ay) = ((fx - ix as f64) as f32, (fy - iy as f64) as f32);
    let at = |x: usize, y: usize| mask.data[y * mask.w + x] as f32 / 255.0;
    let top = at(ix, iy) * (1.0 - ax) + at(jx, iy) * ax;
    let bottom = at(ix, jy) * (1.0 - ax) + at(jx, jy) * ax;
    let p = top * (1.0 - ay) + bottom * ay;
    // Smoothstep between 0.3 and 0.7.
    let t = ((p - 0.3) / 0.4).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Never squeezed into the model's square: it reads people at their true shape.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Square {
    w: usize,
    h: usize,
    left: usize,
    top: usize,
}

impl Square {
    fn of((w, h): (usize, usize)) -> Square {
        let long = w.max(h).max(1) as f64;
        let (sw, sh) = (
            ((w as f64 / long * SIDE as f64).round() as usize).clamp(1, SIDE),
            ((h as f64 / long * SIDE as f64).round() as usize).clamp(1, SIDE),
        );
        Square {
            w: sw,
            h: sh,
            left: (SIDE - sw) / 2,
            top: (SIDE - sh) / 2,
        }
    }
}

fn guide_size((w, h): (f64, f64)) -> (usize, usize) {
    let k = (GUIDE as f64 / w.max(h).max(1.0)).min(1.0);
    (
        ((w * k).round() as usize).max(8),
        ((h * k).round() as usize).max(8),
    )
}

fn shrink(rgb: &[u8], (sw, sh): (usize, usize), (dw, dh): (usize, usize)) -> Vec<u8> {
    let mut out = vec![0u8; dw * dh * 3];
    for y in 0..dh {
        let (y0, y1) = (
            y * sh / dh,
            ((y + 1) * sh / dh).max(y * sh / dh + 1).min(sh),
        );
        for x in 0..dw {
            let (x0, x1) = (
                x * sw / dw,
                ((x + 1) * sw / dw).max(x * sw / dw + 1).min(sw),
            );
            let mut sum = [0u32; 3];
            for yy in y0..y1 {
                for xx in x0..x1 {
                    for c in 0..3 {
                        sum[c] += rgb[(yy * sw + xx) * 3 + c] as u32;
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)).max(1) as u32;
            for c in 0..3 {
                out[(y * dw + x) * 3 + c] = (sum[c] / n) as u8;
            }
        }
    }
    out
}

fn model_input(rgb: &[u8], size: (usize, usize), sq: Square) -> Vec<u8> {
    let small = shrink(rgb, size, (sq.w, sq.h));
    let mut out = vec![0u8; SIDE * SIDE * 3];
    for y in 0..sq.h {
        let from = y * sq.w * 3;
        let to = ((sq.top + y) * SIDE + sq.left) * 3;
        out[to..to + sq.w * 3].copy_from_slice(&small[from..from + sq.w * 3]);
    }
    out
}

fn enlarge(mask: &[u8], sq: Square, (w, h): (usize, usize)) -> Vec<f32> {
    let mut out = vec![0f32; w * h];
    let at = |x: usize, y: usize| mask[(sq.top + y) * SIDE + sq.left + x] as f32 / 255.0;
    for y in 0..h {
        let fy = ((y as f64 + 0.5) * sq.h as f64 / h as f64 - 0.5).clamp(0.0, (sq.h - 1) as f64);
        let (iy, ay) = (fy as usize, (fy - fy.floor()) as f32);
        let jy = (iy + 1).min(sq.h - 1);
        for x in 0..w {
            let fx =
                ((x as f64 + 0.5) * sq.w as f64 / w as f64 - 0.5).clamp(0.0, (sq.w - 1) as f64);
            let (ix, ax) = (fx as usize, (fx - fx.floor()) as f32);
            let jx = (ix + 1).min(sq.w - 1);
            let top = at(ix, iy) * (1.0 - ax) + at(jx, iy) * ax;
            let bottom = at(ix, jy) * (1.0 - ax) + at(jx, jy) * ax;
            out[y * w + x] = top * (1.0 - ay) + bottom * ay;
        }
    }
    out
}

fn box_mean(v: &[f32], (w, h): (usize, usize), r: usize) -> Vec<f32> {
    let mut sum = vec![0f64; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0f64;
        for x in 0..w {
            row += v[y * w + x] as f64;
            sum[(y + 1) * (w + 1) + x + 1] = sum[y * (w + 1) + x + 1] + row;
        }
    }
    let mut out = vec![0f32; w * h];
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(r), (y + r + 1).min(h));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(r), (x + r + 1).min(w));
            let s = sum[y1 * (w + 1) + x1] - sum[y0 * (w + 1) + x1] - sum[y1 * (w + 1) + x0]
                + sum[y0 * (w + 1) + x0];
            out[y * w + x] = (s / ((y1 - y0) * (x1 - x0)) as f64) as f32;
        }
    }
    out
}

/// He, Sun and Tang's guided filter: the coarse mask's edge moves onto the picture's own.
fn fit_edges(guide: &[f32], p: &[f32], size: (usize, usize), r: usize, eps: f32) -> Vec<f32> {
    let mul = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).collect::<Vec<f32>>();
    let mean_i = box_mean(guide, size, r);
    let mean_p = box_mean(p, size, r);
    let mean_ip = box_mean(&mul(guide, p), size, r);
    let mean_ii = box_mean(&mul(guide, guide), size, r);
    let mut a = vec![0f32; p.len()];
    let mut b = vec![0f32; p.len()];
    for n in 0..p.len() {
        let var = mean_ii[n] - mean_i[n] * mean_i[n];
        let cov = mean_ip[n] - mean_i[n] * mean_p[n];
        a[n] = cov / (var + eps);
        b[n] = mean_p[n] - a[n] * mean_i[n];
    }
    let (mean_a, mean_b) = (box_mean(&a, size, r), box_mean(&b, size, r));
    (0..p.len())
        .map(|n| (mean_a[n] * guide[n] + mean_b[n]).clamp(0.0, 1.0))
        .collect()
}

fn read_run(tools: &Tools, run: &Run, model: &Segmenter, outline: bool) -> Result<Vec<Mask>> {
    let [x0, y0, x1, y1] = run.area;
    let size = guide_size(((x1 - x0) * run.picture.0, (y1 - y0) * run.picture.1));
    let sq = Square::of(size);
    let radius = (size.0.max(size.1) / 80).max(2);
    let mut filters = String::new();
    if run.step > 0.0 {
        filters.push_str(&format!("fps={:.6},", 1.0 / run.step));
    }
    filters.push_str(&format!(
        "crop=w=iw*{:.6}:h=ih*{:.6}:x=iw*{x0:.6}:y=ih*{y0:.6},scale={}:{}",
        x1 - x0,
        y1 - y0,
        size.0,
        size.1
    ));
    let mut child = command(tools.ffmpeg()?)
        .args(["-hide_banner", "-v", "error", "-nostdin", "-ss"])
        .arg(format!("{:.4}", run.start))
        .arg("-i")
        .arg(&run.file)
        .args(["-map", "0:v:0", "-an", "-vf"])
        .arg(filters)
        .arg("-frames:v")
        .arg(run.count.max(1).to_string())
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tool_missing(format!("could not start ffmpeg: {e}")))?;
    let mut masks = Vec::new();
    let mut last: Option<Vec<f32>> = None;
    let mut frame = vec![0u8; size.0 * size.1 * 3];
    if let Some(mut stdout) = child.stdout.take() {
        while stdout.read_exact(&mut frame).is_ok() {
            let mut found = model.run(&model_input(&frame, size, sq))?;
            if let Some(last) = &last {
                for (f, l) in found.iter_mut().zip(last) {
                    *f = *f * (1.0 - STEADY) + l * STEADY;
                }
            }
            let mut coarse: Vec<u8> = found
                .iter()
                .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
                .collect();
            // Specks the model finds away from the person would each get an outline: only the largest shape is kept.
            if outline {
                coarse = largest(&spread(&spread(&coarse, u8::min), u8::max));
            }
            let guide: Vec<f32> = frame
                .as_chunks::<3>()
                .0
                .iter()
                .map(|p| (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0)
                .collect();
            let fitted = fit_edges(&guide, &enlarge(&coarse, sq, size), size, radius, 0.004);
            masks.push(Mask {
                w: size.0,
                h: size.1,
                data: fitted.iter().map(|v| (v * 255.0).round() as u8).collect(),
            });
            last = Some(found);
        }
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(Error::ToolFailed {
            tool: "ffmpeg (cut-out)".into(),
            code: out.status.code(),
            stderr: last_lines(&String::from_utf8_lossy(&out.stderr), 15),
        });
    }
    Ok(masks)
}

struct Segmenter {
    plan: std::sync::Arc<TypedRunnableModel>,
}

fn model_error(e: impl std::fmt::Display) -> Error {
    failed(format!("the person cut-out model couldn't run: {e:#}"))
}

impl Segmenter {
    fn load(path: &std::path::Path) -> Result<Self> {
        // Its batch size is named, not a number: tract is told the input's
        // shape and works the rest out.
        let plan = tract_onnx::onnx()
            .with_ignore_value_info(true)
            .with_ignore_output_shapes(true)
            .model_for_path(path)
            .map_err(model_error)?
            .with_input_fact(0, f32::fact([1, 3, SIDE, SIDE]).into())
            .map_err(model_error)?
            .into_optimized()
            .map_err(model_error)?
            .into_runnable()
            .map_err(model_error)?;
        Ok(Self { plan })
    }

    /// How likely each pixel of one RGB frame (`SIDE` square) is a person.
    fn run(&self, rgb: &[u8]) -> Result<Vec<f32>> {
        let n = SIDE * SIDE;
        let mut input = vec![0f32; 3 * n];
        for (i, px) in rgb.as_chunks::<3>().0.iter().enumerate() {
            for c in 0..3 {
                input[c * n + i] = px[c] as f32 / 255.0;
            }
        }
        let tensor = tract_ndarray::Array4::from_shape_vec((1, 3, SIDE, SIDE), input)
            .map_err(model_error)?
            .into_tensor();
        let out = self.plan.run(tvec!(tensor.into())).map_err(model_error)?;
        let first = out.first().ok_or_else(|| model_error("no output"))?;
        let view = first.to_plain_array_view::<f32>().map_err(model_error)?;
        let found: Vec<f32> = view.iter().copied().collect();
        if found.len() != n {
            return Err(model_error(format!(
                "its output has {} values, not {n}: use MediaPipe's selfie segmentation",
                found.len()
            )));
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_of_the_frame_finds_its_point_of_the_picture() {
        // A 1920x1080 picture cropped to fill 1080x1920, its face at 30%
        // across: scaled by 16/9 and moved so the face's centre is centred.
        let (w, h) = (1080.0, 1920.0);
        let k = 1920.0 / 1080.0;
        let left = -(0.3 * 1920.0 * k - w / 2.0);
        let f = Framing {
            picture: (1920.0, 1080.0),
            k,
            left,
            top: 0.0,
            x: 0.0,
            y: 0.0,
            scale: 100.0,
            rotation: 0.0,
        };
        let (u, v) = f.source((w, h), (w / 2.0, h / 2.0));
        assert!((u - 0.3).abs() < 1e-9 && (v - 0.5).abs() < 1e-9, "{u} {v}");
        // Punched in to 200%: the frame's corner shows a quarter of the way
        // out from the middle.
        let zoomed = Framing { scale: 200.0, ..f };
        let (u0, _) = zoomed.source((w, h), (0.0, h / 2.0));
        let (u1, _) = f.source((w, h), (w / 4.0, h / 2.0));
        assert!((u0 - u1).abs() < 1e-9);
        // Moved right by 10% of the frame: what was 108 px left is centred.
        let moved = Framing { x: 10.0, ..f };
        let (a, _) = moved.source((w, h), (w / 2.0 + 108.0, h / 2.0));
        assert!((a - 0.3).abs() < 1e-9);
    }

    #[test]
    fn the_person_is_firm_inside_and_nothing_outside() {
        let mut data = vec![0u8; SIDE * SIDE];
        for y in 0..SIDE {
            for x in SIDE / 2..SIDE {
                data[y * SIDE + x] = 255;
            }
        }
        let mask = Mask {
            w: SIDE,
            h: SIDE,
            data,
        };
        assert_eq!(sample(&mask, 0.9, 0.5), 1.0);
        assert_eq!(sample(&mask, 0.1, 0.5), 0.0);
        assert_eq!(sample(&mask, 1.2, 0.5), 0.0);
        let edge = sample(&mask, 0.5, 0.5);
        assert!(edge > 0.0 && edge < 1.0, "{edge}");
    }

    #[test]
    fn an_outlined_person_loses_specks_but_keeps_their_shape() {
        let mut mask = vec![0u8; SIDE * SIDE];
        for y in 100..200 {
            for x in 100..180 {
                mask[y * SIDE + x] = 255;
            }
        }
        mask[20 * SIDE + 20] = 255;
        let opened = spread(&spread(&mask, u8::min), u8::max);
        assert_eq!(opened[20 * SIDE + 20], 0, "a speck goes");
        assert_eq!(opened, {
            let mut m = mask.clone();
            m[20 * SIDE + 20] = 0;
            m
        });
        // A patch apart from the person, too big to be a speck, goes too.
        let mut patch = opened.clone();
        for y in 20..40 {
            for x in 20..40 {
                patch[y * SIDE + x] = 200;
            }
        }
        assert_eq!(largest(&patch), opened);
    }

    #[test]
    fn a_wide_picture_sits_whole_in_the_models_square() {
        let sq = Square::of((640, 360));
        assert_eq!(
            sq,
            Square {
                w: 256,
                h: 144,
                left: 0,
                top: 56
            }
        );
        let input = model_input(&vec![200u8; 640 * 360 * 3], (640, 360), sq);
        assert_eq!(input[(10 * SIDE + 10) * 3], 0, "black above it");
        assert_eq!(input[(128 * SIDE + 10) * 3], 200, "the picture, unsqueezed");
        let tall = Square::of((360, 640));
        assert_eq!((tall.w, tall.h, tall.left, tall.top), (144, 256, 56, 0));
    }

    #[test]
    fn the_masks_edge_moves_onto_the_persons_real_outline() {
        let (w, h) = (240, 40);
        let guide: Vec<f32> = (0..w * h)
            .map(|n| if n % w < 120 { 0.1 } else { 0.9 })
            .collect();
        let coarse: Vec<f32> = (0..w * h)
            .map(|n| ((122.0 - (n % w) as f32) / 12.0).clamp(0.0, 1.0))
            .collect();
        assert_eq!(
            coarse[20 * w..21 * w].iter().position(|&v| v < 0.5),
            Some(117)
        );
        let fitted = fit_edges(&guide, &coarse, (w, h), 8, 0.004);
        let row = &fitted[20 * w..21 * w];
        let edge = row.iter().position(|&v| v < 0.5).unwrap_or(w);
        assert!((119..=121).contains(&edge), "edge at {edge}");
        assert!(
            row[60] > 0.99 && row[200] < 0.01,
            "{} {}",
            row[60],
            row[200]
        );
    }
}
