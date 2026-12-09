// SPDX-License-Identifier: AGPL-3.0-only
//! Components say what goes where at a time and never touch the rasteriser.
//! The same list is painted, read by the checks and compared between two
//! times to see how fast things move, for motion blur.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use vello_cpu::color::AlphaColor;
use vello_cpu::kurbo::{Affine, BezPath, Point, Rect, RoundedRect, Shape, Vec2};

use vello_cpu::peniko::{ImageQuality, ImageSampler};
use vello_cpu::{Image, ImageSource, Pixmap, RenderContext, Resources};

use crate::look::Color;
use crate::text::Word;

#[derive(Clone, Debug)]
pub(crate) enum Item {
    Plate {
        rect: Rect,
        radius: f64,
        color: Color,
    },
    /// `blur` is its standard deviation, in pixels.
    Shadow {
        rect: Rect,
        radius: f64,
        blur: f64,
        color: Color,
    },
    /// `color`'s alpha is the word's opacity. `backing` is the plate it sits
    /// on (none: the picture); a decoration (a quote mark) isn't read as text
    /// by the checks.
    Word {
        word: Arc<Word>,
        offset: Vec2,
        color: Color,
        backing: Option<Color>,
        size: f64,
        weight: f64,
        decor: bool,
    },
    Shape {
        path: Arc<BezPath>,
        transform: Affine,
        color: Color,
    },
    /// Only what's inside `rect` shows, until the matching `Pop`.
    Clip(Rect),
    /// Everything until the matching `Pop` is moved by `transform` and
    /// faded by `opacity`.
    Group {
        transform: Affine,
        opacity: f64,
    },
    Pop,
}

fn paint_of(c: Color) -> AlphaColor<vello_cpu::color::Srgb> {
    AlphaColor::from_rgba8(c.r, c.g, c.b, c.a)
}

/// A soft shadow's blur, drawn once at a quarter of the resolution (a blur
/// has no fine detail) and laid down every frame as an image: drawing it
/// exactly each frame costs most of a frame's time.
const SHADOW_SCALE: f64 = 4.0;

/// Keyed by size, corner and blur, in eighths of a pixel.
#[derive(Default)]
pub(crate) struct Shadows(HashMap<(i64, i64, i64, i64), Arc<Pixmap>>);

impl Shadows {
    /// With the room its blur reaches around it (3 deviations), in pixels of
    /// `1 / SHADOW_SCALE`.
    fn get(
        &mut self,
        resources: &mut Resources,
        size: (f64, f64),
        radius: f64,
        blur: f64,
    ) -> Arc<Pixmap> {
        let q = |v: f64| (v * 8.0).round() as i64;
        let key = (q(size.0), q(size.1), q(radius), q(blur));
        self.0
            .entry(key)
            .or_insert_with(|| {
                let k = SHADOW_SCALE;
                let pad = 3.0 * blur;
                let w = ((size.0 + 2.0 * pad) / k).ceil().clamp(1.0, 8192.0) as u16;
                let h = ((size.1 + 2.0 * pad) / k).ceil().clamp(1.0, 8192.0) as u16;
                let mut ctx = RenderContext::new(w, h);
                ctx.set_paint(AlphaColor::from_rgba8(0, 0, 0, 255));
                let rect = Rect::new(pad / k, pad / k, (pad + size.0) / k, (pad + size.1) / k);
                ctx.fill_blurred_rounded_rect(&rect, (radius / k) as f32, (blur / k) as f32);
                ctx.flush();
                let mut pixmap = Pixmap::new(w, h);
                ctx.render(&mut pixmap, resources);
                Arc::new(pixmap)
            })
            .clone()
    }
}

pub(crate) fn paint(
    ctx: &mut RenderContext,
    resources: &mut Resources,
    shadows: &mut Shadows,
    items: &[Item],
    scale: f64,
) {
    let mut transform = Affine::scale(scale);
    let mut stack: Vec<(Affine, bool)> = Vec::new();
    for item in items {
        match item {
            Item::Plate {
                rect,
                radius,
                color,
            } => {
                ctx.set_transform(transform);
                ctx.set_paint(paint_of(*color));
                ctx.fill_path(&RoundedRect::from_rect(*rect, *radius).to_path(0.05));
            }
            Item::Shadow {
                rect,
                radius,
                blur,
                color,
            } => {
                let sprite = shadows.get(resources, (rect.width(), rect.height()), *radius, *blur);
                let pad = 3.0 * blur;
                let area = rect.inflate(pad, pad);
                ctx.set_transform(transform);
                ctx.set_paint_transform(
                    Affine::translate(area.origin().to_vec2()) * Affine::scale(SHADOW_SCALE),
                );
                // The shadow is black: its colour is how dark it is.
                ctx.set_paint(Image {
                    image: ImageSource::Pixmap(sprite),
                    sampler: ImageSampler::new()
                        .with_quality(ImageQuality::Medium)
                        .with_alpha(color.opacity() as f32),
                });
                ctx.fill_rect(&area);
                ctx.reset_paint_transform();
            }
            Item::Word {
                word,
                offset,
                color,
                ..
            } => {
                ctx.set_transform(transform * Affine::translate(*offset));
                ctx.set_paint(paint_of(*color));
                for run in &word.runs {
                    // Unhinted outlines: hinting snaps to pixels, which
                    // makes moving text shimmer. A glyph a font can't draw
                    // is left out rather than failing the frame.
                    let _ = ctx
                        .glyph_run(resources, &run.font)
                        .font_size(run.size)
                        .normalized_coords(&run.coords)
                        .hint(false)
                        .fill_glyphs(run.glyphs.iter().copied());
                }
            }
            Item::Shape {
                path,
                transform: placed,
                color,
            } => {
                ctx.set_transform(transform * *placed);
                ctx.set_paint(paint_of(*color));
                ctx.fill_path(path);
            }
            Item::Clip(rect) => {
                ctx.set_transform(transform);
                ctx.push_clip_layer(&rect.to_path(0.05));
                stack.push((transform, true));
            }
            Item::Group {
                transform: t,
                opacity,
            } => {
                let faded = *opacity < 0.999;
                if faded {
                    ctx.push_opacity_layer(opacity.max(0.0) as f32);
                }
                stack.push((transform, faded));
                transform *= *t;
            }
            Item::Pop => {
                if let Some((before, layer)) = stack.pop() {
                    if layer {
                        ctx.pop_layer();
                    }
                    transform = before;
                }
            }
        }
    }
    while let Some((_, layer)) = stack.pop() {
        if layer {
            ctx.pop_layer();
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Seen {
    pub word: Arc<Word>,
    /// Before any clip.
    pub rect: Rect,
    pub clip: Option<Rect>,
    /// Pixels, as drawn.
    pub size: f64,
    pub weight: f64,
    /// Its colour, alpha included, before group fades.
    pub color: Color,
    /// Group fades times the colour's alpha.
    pub opacity: f64,
    pub backing: Option<Color>,
}

fn walk(items: &[Item], mut each: impl FnMut(&Item, Affine, Option<Rect>, f64)) {
    let mut transform = Affine::IDENTITY;
    let mut clip: Option<Rect> = None;
    let mut opacity = 1.0;
    let mut stack: Vec<(Affine, Option<Rect>, f64)> = Vec::new();
    for item in items {
        each(item, transform, clip, opacity);
        match item {
            Item::Clip(rect) => {
                stack.push((transform, clip, opacity));
                let r = transform.transform_rect_bbox(*rect);
                clip = Some(clip.map_or(r, |c| c.intersect(r)));
            }
            Item::Group {
                transform: t,
                opacity: o,
            } => {
                stack.push((transform, clip, opacity));
                transform *= *t;
                opacity *= o.clamp(0.0, 1.0);
            }
            Item::Pop => {
                if let Some((t, c, o)) = stack.pop() {
                    transform = t;
                    clip = c;
                    opacity = o;
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn seen(items: &[Item]) -> Vec<Seen> {
    let mut out = Vec::new();
    walk(items, |item, transform, clip, fade| {
        if let Item::Word {
            word,
            offset,
            color,
            backing,
            size,
            weight,
            decor: false,
        } = item
        {
            let t = transform * Affine::translate(*offset);
            let scale = t.determinant().abs().sqrt();
            out.push(Seen {
                word: word.clone(),
                rect: t.transform_rect_bbox(word.rect),
                clip,
                size: size * scale,
                weight: *weight,
                color: *color,
                opacity: fade * color.opacity(),
                backing: *backing,
            });
        }
    });
    out
}

/// The corners of every shape in a frame, in frame pixels.
fn corners(items: &[Item]) -> Vec<Point> {
    let mut out = Vec::new();
    walk(items, |item, transform, _, _| {
        let rect = match item {
            Item::Plate { rect, .. } | Item::Shadow { rect, .. } | Item::Clip(rect) => *rect,
            Item::Word { word, offset, .. } => word.rect + *offset,
            Item::Shape {
                path, transform: t, ..
            } => t.transform_rect_bbox(path.bounding_box()),
            _ => return,
        };
        for p in [
            Point::new(rect.x0, rect.y0),
            Point::new(rect.x1, rect.y0),
            Point::new(rect.x0, rect.y1),
            Point::new(rect.x1, rect.y1),
        ] {
            out.push(transform * p);
        }
    });
    out
}

/// How far anything moves between two frames of the same graphic, in
/// frame pixels; infinite when they aren't made of the same things.
pub(crate) fn movement(a: &[Item], b: &[Item]) -> f64 {
    let (pa, pb) = (corners(a), corners(b));
    if pa.len() != pb.len() {
        return f64::INFINITY;
    }
    pa.iter()
        .zip(&pb)
        .map(|(p, q)| p.distance(*q))
        .fold(0.0, f64::max)
}

/// A fingerprint of what a frame shows: equal when nothing visible moved
/// by an eighth of a pixel or faded by a step.
pub(crate) fn signature(items: &[Item]) -> u64 {
    let mut h = DefaultHasher::new();
    let q = |v: f64| (v * 8.0).round() as i64;
    walk(items, |item, transform, _, fade| {
        let opaque = |c: &Color| (c.opacity() * fade * 255.0).round() as i64;
        match item {
            Item::Plate { rect, color, .. } | Item::Shadow { rect, color, .. } => {
                let r = transform.transform_rect_bbox(*rect);
                (q(r.x0), q(r.y0), q(r.x1), q(r.y1), opaque(color)).hash(&mut h);
            }
            Item::Word {
                word,
                offset,
                color,
                ..
            } => {
                let r = transform.transform_rect_bbox(word.rect + *offset);
                (
                    &word.text,
                    q(r.x0),
                    q(r.y0),
                    q(r.x1),
                    q(r.y1),
                    opaque(color),
                )
                    .hash(&mut h);
            }
            Item::Shape {
                path,
                transform: t,
                color,
            } => {
                let r = (transform * *t).transform_rect_bbox(path.bounding_box());
                (q(r.x0), q(r.y0), q(r.x1), q(r.y1), opaque(color)).hash(&mut h);
            }
            Item::Clip(rect) => {
                let r = transform.transform_rect_bbox(*rect);
                (q(r.x0), q(r.y0), q(r.x1), q(r.y1)).hash(&mut h);
            }
            Item::Group { .. } | Item::Pop => {}
        }
    });
    h.finish()
}
