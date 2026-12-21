use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use vello_cpu::kurbo::{Affine, BezPath, Cap, Join, Point, Rect, Stroke};
use vello_cpu::peniko::{Extend, ImageAlphaType, ImageQuality, ImageSampler};
use vello_cpu::{Image, ImageSource, PixelMetadata, Pixmap, RenderContext};

use crate::look::{Color, Ground};

#[derive(Clone, Debug)]
pub(crate) struct Spec {
    pub kind: Ground,
    pub base: Color,
    pub accent: Color,
    pub ink: Color,
    pub area: Rect,
    pub t: f64,
    /// Grain changes once a frame, so a frame's motion blur never smears it.
    pub frame: u64,
    pub opacity: f64,
}

impl Spec {
    pub fn moving(&self) -> bool {
        !matches!(self.kind, Ground::Flat | Ground::Paper)
    }
}

pub(crate) fn paint(ctx: &mut RenderContext, spec: &Spec, transform: Affine) {
    let area = transform.transform_rect_bbox(spec.area);
    if area.width() < 1.0 || area.height() < 1.0 || spec.opacity <= 0.0 {
        return;
    }
    ctx.set_transform(Affine::IDENTITY);
    let grain = match spec.kind {
        Ground::Flat => return,
        Ground::Contour => {
            contour(ctx, spec, area);
            0.0
        }
        Ground::Paper => {
            field(ctx, spec, area);
            0.7
        }
        Ground::Gradient | Ground::Rays => {
            field(ctx, spec, area);
            1.0
        }
    };
    let tile = grain_tile();
    let frame = if spec.moving() { spec.frame } else { 0 };
    let side = tile.width() as f64;
    let shift = (
        (hash(frame as i32, 1, 9) * side).floor(),
        (hash(frame as i32, 2, 9) * side).floor(),
    );
    ctx.set_paint_transform(Affine::translate((area.x0 - shift.0, area.y0 - shift.1)));
    ctx.set_paint(Image {
        image: ImageSource::Pixmap(tile),
        sampler: ImageSampler::new()
            .with_extend(Extend::Repeat)
            .with_quality(ImageQuality::Low)
            .with_alpha((grain * spec.opacity).clamp(0.0, 1.0) as f32),
    });
    ctx.fill_rect(&area);
    ctx.reset_paint_transform();
}

/// Smooth fields are worked out an eighth of the size and stretched: they
/// have no detail to lose, and a frame's worth costs well under a millisecond.
fn field(ctx: &mut RenderContext, spec: &Spec, area: Rect) {
    let lw = (area.width() / 8.0).ceil().clamp(2.0, 1024.0) as usize;
    let lh = (area.height() / 8.0).ceil().clamp(2.0, 1024.0) as usize;
    let aspect = area.width() / area.height();
    let light = spec.base.luminance() > 0.4;
    let (base, accent, ink) = (rgb(spec.base), rgb(spec.accent), rgb(spec.ink));
    let t = spec.t;
    let mut data = vec![0u8; lw * lh * 4];
    for y in 0..lh {
        for x in 0..lw {
            let (u, v) = ((x as f64 + 0.5) / lw as f64, (y as f64 + 0.5) / lh as f64);
            let p = Point::new(u * aspect, v);
            let mut c = base;
            match spec.kind {
                Ground::Gradient => {
                    let s = if light { 0.28 } else { 0.34 };
                    // A yellow dimmed toward black reads olive; a little warmer, it reads as light.
                    let lead = if light { accent } else { hue(accent, -14.0) };
                    let blobs = [
                        (
                            lead,
                            s,
                            0.72,
                            Point::new(
                                aspect * (0.78 + 0.1 * (0.23 * t + 1.0).sin()),
                                0.25 + 0.12 * (0.19 * t).cos(),
                            ),
                        ),
                        (
                            scaled(hue(accent, -32.0), 0.9),
                            0.9 * s,
                            0.62,
                            Point::new(
                                aspect * (0.18 + 0.1 * (0.17 * t + 2.0).sin()),
                                0.9 + 0.1 * (0.21 * t + 0.5).cos(),
                            ),
                        ),
                        // Light, not a third hue: a hue turned the other way reads olive
                        // on dark yellows and violet on blues.
                        (
                            ink,
                            if light { 0.05 } else { 0.07 },
                            0.5,
                            Point::new(
                                aspect * (0.5 + 0.22 * (0.13 * t).cos()),
                                0.55 + 0.18 * (0.15 * t + 1.3).sin(),
                            ),
                        ),
                    ];
                    for (color, strength, r, centre) in blobs {
                        let d2 = (p - centre).hypot2();
                        c = mix(c, color, strength * (-d2 / (r * r)).exp());
                    }
                }
                Ground::Rays => {
                    let origin = Point::new(0.5 * aspect, -0.12);
                    let d = p - origin;
                    let r = d.hypot();
                    let turn = d.y.atan2(d.x) - 0.025 * t;
                    let ray = (0.5 + 0.5 * (13.0 * turn).cos()).powi(6);
                    let glow = (-(r / 0.62).powi(2)).exp();
                    let halo = (-(r / 1.25).powi(2)).exp();
                    let lit = (0.85 * glow + 0.4 * ray * halo).min(1.0);
                    c = mix(c, accent, 0.9 * lit);
                    c = mix(c, ink, 0.45 * glow.powi(3));
                }
                Ground::Paper => {
                    let n = fbm(p.x * 3.0, p.y * 3.0, 0.0) + 0.5 * fbm(p.x * 14.0, p.y * 9.0, 4.0);
                    let lift = 0.03 * n;
                    c = [c[0] + lift, c[1] + lift, c[2] + lift * 0.9];
                }
                Ground::Flat | Ground::Contour => {}
            }
            let edge = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() * 1.4;
            let dim = match spec.kind {
                Ground::Paper => 0.07,
                _ if light => 0.0,
                _ => 0.25,
            };
            let keep = 1.0 - dim * smooth(0.35, 1.0, edge);
            let at = (y * lw + x) * 4;
            for (o, v) in data[at..at + 3].iter_mut().zip(c) {
                *o = (v * keep * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            data[at + 3] = 255;
        }
    }
    let metadata = PixelMetadata {
        may_have_transparency: false,
        alpha_type: ImageAlphaType::AlphaPremultiplied,
    };
    let pixmap = Pixmap::from_parts(data, lw as u16, lh as u16, metadata);
    ctx.set_paint_transform(
        Affine::translate(area.origin().to_vec2())
            * Affine::scale_non_uniform(area.width() / lw as f64, area.height() / lh as f64),
    );
    ctx.set_paint(Image {
        image: ImageSource::Pixmap(Arc::new(pixmap)),
        sampler: ImageSampler::new()
            .with_quality(ImageQuality::Medium)
            .with_alpha(spec.opacity.clamp(0.0, 1.0) as f32),
    });
    ctx.fill_rect(&area);
    ctx.reset_paint_transform();
}

fn contour(ctx: &mut RenderContext, spec: &Spec, area: Rect) {
    let (w, h) = (area.width(), area.height());
    let cell = (h / 70.0).max(3.0);
    let (gw, gh) = (
        (w / cell).ceil() as usize + 1,
        (h / cell).ceil() as usize + 1,
    );
    let z = 0.05 * spec.t;
    let height: Vec<f64> = (0..gh * gw)
        .map(|n| {
            let (i, j) = (n % gw, n / gw);
            fbm(i as f64 * cell / h * 2.4, j as f64 * cell / h * 2.4, z)
        })
        .collect();
    let at = |i: usize, j: usize| height[j * gw + i];
    let node =
        |i: usize, j: usize| Point::new(area.x0 + i as f64 * cell, area.y0 + j as f64 * cell);
    let light = spec.base.luminance() > 0.4;
    let tone = |k: f64| spec.base.mix(spec.ink, k).fade(spec.opacity);
    let (soft, strong) = if light {
        (tone(0.11), tone(0.2))
    } else {
        (tone(0.13), tone(0.24))
    };
    let width = (h / 1080.0 * 1.3).max(0.6);
    for step in -8i32..=8 {
        let level = step as f64 * 0.1;
        let mut lines = BezPath::new();
        for chain in chains(gw, gh, &at, level) {
            let points: Vec<Point> = chain
                .iter()
                .map(|e| crossing(*e, &at, &node, level))
                .collect();
            let Some((first, rest)) = points.split_first() else {
                continue;
            };
            lines.move_to(*first);
            for pair in points.windows(2).skip(1) {
                lines.quad_to(pair[0], pair[0].midpoint(pair[1]));
            }
            if let Some(last) = rest.last() {
                lines.line_to(*last);
            }
        }
        let color = if step % 4 == 0 { strong } else { soft };
        ctx.set_paint(vello_cpu::color::AlphaColor::from_rgba8(
            color.r, color.g, color.b, color.a,
        ));
        ctx.set_stroke(
            Stroke::new(width)
                .with_join(Join::Round)
                .with_caps(Cap::Round),
        );
        ctx.stroke_path(&lines);
    }
}

/// An edge between two neighbouring grid nodes: the node and whether it
/// runs down rather than across.
type Edge = (usize, usize, bool);

fn crossing(
    (i, j, down): Edge,
    at: &impl Fn(usize, usize) -> f64,
    node: &impl Fn(usize, usize) -> Point,
    level: f64,
) -> Point {
    let (i2, j2) = if down { (i, j + 1) } else { (i + 1, j) };
    let (a, b) = (at(i, j), at(i2, j2));
    let k = if (b - a).abs() < 1e-12 {
        0.5
    } else {
        ((level - a) / (b - a)).clamp(0.0, 1.0)
    };
    node(i, j).lerp(node(i2, j2), k)
}

/// Marching squares, joined into runs of edges.
fn chains(gw: usize, gh: usize, at: &impl Fn(usize, usize) -> f64, level: f64) -> Vec<Vec<Edge>> {
    let mut links: HashMap<Edge, Vec<usize>> = HashMap::new();
    let mut pieces: Vec<[Edge; 2]> = Vec::new();
    for j in 0..gh - 1 {
        for i in 0..gw - 1 {
            let above = |a: usize, b: usize| at(a, b) > level;
            let case = (above(i, j) as u8)
                | ((above(i + 1, j) as u8) << 1)
                | ((above(i + 1, j + 1) as u8) << 2)
                | ((above(i, j + 1) as u8) << 3);
            let (top, right, bottom, left) = (
                (i, j, false),
                (i + 1, j, true),
                (i, j + 1, false),
                (i, j, true),
            );
            let found: &[[Edge; 2]] = match case {
                1 | 14 => &[[left, top]],
                2 | 13 => &[[top, right]],
                3 | 12 => &[[left, right]],
                4 | 11 => &[[right, bottom]],
                6 | 9 => &[[top, bottom]],
                7 | 8 => &[[left, bottom]],
                5 => &[[left, top], [right, bottom]],
                10 => &[[top, right], [left, bottom]],
                _ => &[],
            };
            for piece in found {
                for e in piece {
                    links.entry(*e).or_default().push(pieces.len());
                }
                pieces.push(*piece);
            }
        }
    }
    let mut used = vec![false; pieces.len()];
    let mut out = Vec::new();
    for start in 0..pieces.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut chain = vec![pieces[start][0], pieces[start][1]];
        for forward in [true, false] {
            loop {
                let end = if forward {
                    chain[chain.len() - 1]
                } else {
                    chain[0]
                };
                let next = links
                    .get(&end)
                    .and_then(|ps| ps.iter().copied().find(|p| !used[*p]));
                let Some(p) = next else { break };
                used[p] = true;
                let other = if pieces[p][0] == end {
                    pieces[p][1]
                } else {
                    pieces[p][0]
                };
                if forward {
                    chain.push(other);
                } else {
                    chain.insert(0, other);
                }
            }
        }
        out.push(chain);
    }
    out
}

fn grain_tile() -> Arc<Pixmap> {
    static TILE: OnceLock<Arc<Pixmap>> = OnceLock::new();
    TILE.get_or_init(|| {
        let side = 256usize;
        let mut data = vec![0u8; side * side * 4];
        for (n, px) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = hash((n % side) as i32, (n / side) as i32, 7);
            let a = ((v - 0.5).abs() * 2.0 * 26.0).round() as u8;
            let c = if v > 0.5 { a } else { 0 };
            *px = [c, c, c, a];
        }
        let metadata = PixelMetadata {
            may_have_transparency: true,
            alpha_type: ImageAlphaType::AlphaPremultiplied,
        };
        Arc::new(Pixmap::from_parts(data, side as u16, side as u16, metadata))
    })
    .clone()
}

fn rgb(c: Color) -> [f64; 3] {
    [c.r as f64 / 255.0, c.g as f64 / 255.0, c.b as f64 / 255.0]
}

fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Turned about the grey axis, so its lightness stays about the same.
fn hue(c: [f64; 3], degrees: f64) -> [f64; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let third = (1.0 - cos) / 3.0;
    let root = (1.0f64 / 3.0).sqrt() * sin;
    let (a, b, d) = (cos + third, third - root, third + root);
    [
        (a * c[0] + b * c[1] + d * c[2]).clamp(0.0, 1.0),
        (d * c[0] + a * c[1] + b * c[2]).clamp(0.0, 1.0),
        (b * c[0] + d * c[1] + a * c[2]).clamp(0.0, 1.0),
    ]
}

fn scaled(c: [f64; 3], k: f64) -> [f64; 3] {
    [c[0] * k, c[1] * k, c[2] * k]
}

fn smooth(from: f64, to: f64, x: f64) -> f64 {
    let k = ((x - from) / (to - from)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

fn hash(x: i32, y: i32, z: i32) -> f64 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    h as f64 / u32::MAX as f64
}

fn noise(x: f64, y: f64, z: f64) -> f64 {
    let (fx, fy, fz) = (x.floor(), y.floor(), z.floor());
    let (ix, iy, iz) = (fx as i32, fy as i32, fz as i32);
    let s = |v: f64| v * v * (3.0 - 2.0 * v);
    let (u, v, w) = (s(x - fx), s(y - fy), s(z - fz));
    let lerp = |a: f64, b: f64, k: f64| a + (b - a) * k;
    let plane = |z: i32| {
        lerp(
            lerp(hash(ix, iy, z), hash(ix + 1, iy, z), u),
            lerp(hash(ix, iy + 1, z), hash(ix + 1, iy + 1, z), u),
            v,
        )
    };
    lerp(plane(iz), plane(iz + 1), w)
}

/// About -1 to 1.
fn fbm(x: f64, y: f64, z: f64) -> f64 {
    let n = noise(x, y, z)
        + 0.5 * noise(2.0 * x + 17.0, 2.0 * y + 9.0, z)
        + 0.25 * noise(4.0 * x + 5.0, 4.0 * y + 31.0, z);
    n / 1.75 * 2.0 - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contour_lines_join_into_runs_and_close_round_a_peak() {
        let at = |i: usize, j: usize| {
            let (x, y) = (i as f64 - 4.0, j as f64 - 4.0);
            -(x * x + y * y).sqrt()
        };
        let chains = chains(9, 9, &at, -2.5);
        assert_eq!(chains.len(), 1, "{chains:?}");
        let ring = &chains[0];
        assert_eq!(ring.first(), ring.last(), "a ring ends where it starts");
        assert!(ring.len() > 8);
    }

    #[test]
    fn the_same_place_and_time_give_the_same_ground() {
        assert_eq!(fbm(1.3, 2.7, 0.4), fbm(1.3, 2.7, 0.4));
        assert!((-1.0..=1.0).contains(&fbm(0.2, 5.1, 3.3)));
        assert_ne!(hash(3, 4, 5), hash(4, 3, 5));
    }
}
