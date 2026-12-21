//! Components say what goes where at a time and never touch the rasteriser.
//! The same list is painted, read by the checks and compared between two
//! times to see how fast things move, for motion blur.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use vello_cpu::color::AlphaColor;
use vello_cpu::kurbo::{Affine, BezPath, Cap, Join, Point, Rect, RoundedRect, Shape, Stroke, Vec2};

use vello_cpu::filter_effects::{EdgeMode, Filter, FilterPrimitive};
use vello_cpu::peniko::{BlendMode, Compose, Gradient, ImageQuality, ImageSampler, Mix};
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
    /// Its end is cut square when an arrowhead covers it.
    Stroke {
        path: Arc<BezPath>,
        color: Color,
        width: f64,
        flat_end: bool,
    },
    Graded {
        path: Arc<BezPath>,
        blend: Arc<Blend>,
    },
    /// Cropped to fill `rect`, shown inside `path`.
    Picture {
        image: Arc<Pixmap>,
        path: Arc<BezPath>,
        rect: Rect,
    },
    Glow {
        sprite: Arc<Pixmap>,
        area: Rect,
        opacity: f64,
    },
    Ground(Arc<crate::ground::Spec>),
    /// `outline` is already turned; `rect` isn't.
    Warped {
        image: Arc<Pixmap>,
        rect: Rect,
        outline: Arc<BezPath>,
        turn: Turn,
        alpha: f64,
    },
    /// `drawn` below 1 is how far its outlines have drawn on.
    Vector {
        art: Arc<crate::vector::Vector>,
        drawn: f64,
    },
    /// Only what's inside `rect` shows, until the matching `Pop`.
    Clip(Rect),
    /// As `Clip`, for a shape that isn't a box; the checks read its box.
    ClipPath(Arc<BezPath>),
    /// Everything until the matching `Pop` is moved by `transform` and
    /// faded by `opacity`.
    Group {
        transform: Affine,
        opacity: f64,
    },
    Pop,
}

/// `pivot` and `depth`, the eye's distance from the frame, are in frame pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Turn {
    pub pivot: Point,
    /// Degrees: its top away, then its right side away.
    pub tilt: [f64; 2],
    pub depth: f64,
}

impl Turn {
    pub fn at(&self, p: Point) -> Point {
        let (sx, cx) = self.tilt[0].to_radians().sin_cos();
        let (sy, cy) = self.tilt[1].to_radians().sin_cos();
        let (x, y) = (p.x - self.pivot.x, p.y - self.pivot.y);
        let z = -y * sx;
        let (x2, z2) = (x * cy - z * sy, z * cy + x * sy);
        // Past the eye, the projection would turn inside out.
        let s = self.depth / (self.depth + z2).max(0.05 * self.depth);
        Point::new(self.pivot.x + x2 * s, self.pivot.y + y * cx * s)
    }

    pub fn path(&self, path: &BezPath) -> BezPath {
        use vello_cpu::kurbo::PathEl;
        path.elements()
            .iter()
            .map(|el| match *el {
                PathEl::MoveTo(a) => PathEl::MoveTo(self.at(a)),
                PathEl::LineTo(a) => PathEl::LineTo(self.at(a)),
                PathEl::QuadTo(a, b) => PathEl::QuadTo(self.at(a), self.at(b)),
                PathEl::CurveTo(a, b, c) => PathEl::CurveTo(self.at(a), self.at(b), self.at(c)),
                PathEl::ClosePath => PathEl::ClosePath,
            })
            .collect()
    }
}

/// Image paints are affine, so a turned picture is laid in small cells,
/// each near enough to flat.
const CELLS: usize = 12;

fn warped(ctx: &mut RenderContext, image: &Arc<Pixmap>, rect: Rect, turn: &Turn, alpha: f64) {
    let (w, h) = (image.width() as f64, image.height() as f64);
    let k = (rect.width() / w).max(rect.height() / h);
    let corner = rect.center() - Vec2::new(w * k, h * k) / 2.0;
    let onto = Affine::translate(corner.to_vec2()) * Affine::scale(k);
    let (cw, ch) = (rect.width() / CELLS as f64, rect.height() / CELLS as f64);
    // Cells overlap by a pixel to hide their seams, and replace what's under them so a
    // see-through shadow isn't darker there.
    ctx.set_blend_mode(BlendMode::new(Mix::Normal, Compose::Copy));
    for j in 0..CELLS {
        for i in 0..CELLS {
            let (u, v) = (rect.x0 + i as f64 * cw, rect.y0 + j as f64 * ch);
            let p = [
                turn.at(Point::new(u, v)),
                turn.at(Point::new(u + cw, v)),
                turn.at(Point::new(u + cw, v + ch)),
                turn.at(Point::new(u, v + ch)),
            ];
            let (ex, ey) = ((p[1] - p[0]) / cw, (p[3] - p[0]) / ch);
            let cell =
                Affine::new([ex.x, ex.y, ey.x, ey.y, p[0].x, p[0].y]) * Affine::translate((-u, -v));
            let (across, down) = (ex / ex.hypot().max(1e-6), ey / ey.hypot().max(1e-6));
            let mut quad = BezPath::new();
            quad.move_to(p[0] - across - down);
            quad.line_to(p[1] + across - down);
            quad.line_to(p[2] + across + down);
            quad.line_to(p[3] - across + down);
            quad.close_path();
            laid(ctx, image, cell * onto, ImageQuality::Medium, alpha);
            ctx.fill_path(&quad);
        }
    }
    ctx.set_blend_mode(BlendMode::default());
    ctx.reset_paint_transform();
}

/// Colours blending from `from` to `to`, or out from `from` to as far as
/// `to` when radial.
#[derive(Clone, Debug)]
pub(crate) struct Blend {
    pub from: Point,
    pub to: Point,
    pub radial: bool,
    pub colors: Vec<Color>,
}

fn paint_of(c: Color) -> AlphaColor<vello_cpu::color::Srgb> {
    AlphaColor::from_rgba8(c.r, c.g, c.b, c.a)
}

fn laid(
    ctx: &mut RenderContext,
    sprite: &Arc<Pixmap>,
    place: Affine,
    quality: ImageQuality,
    alpha: f64,
) {
    ctx.set_paint_transform(place);
    ctx.set_paint(Image {
        image: ImageSource::Pixmap(sprite.clone()),
        sampler: ImageSampler::new()
            .with_quality(quality)
            .with_alpha(alpha.clamp(0.0, 1.0) as f32),
    });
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

/// Blurred at a quarter of the size, then made full size once: sampling a
/// small sprite up every frame costs several times more than copying one.
pub(crate) fn glow(items: &[Item], area: Rect, blur: f64) -> (Arc<Pixmap>, Rect) {
    let k = SHADOW_SCALE;
    let area = area.inflate(3.0 * blur, 3.0 * blur);
    let w = (area.width() / k).ceil().clamp(1.0, 2048.0) as u16;
    let h = (area.height() / k).ceil().clamp(1.0, 2048.0) as u16;
    let mut ctx = RenderContext::new(w, h);
    let mut resources = Resources::new();
    ctx.push_filter_layer(Filter::from_primitive(FilterPrimitive::gaussian_blur(
        (blur / k) as f32,
        EdgeMode::None,
    )));
    let mut moved = vec![Item::Group {
        transform: Affine::translate(-area.origin().to_vec2()),
        opacity: 1.0,
    }];
    moved.extend(items.iter().cloned());
    moved.push(Item::Pop);
    paint(
        &mut ctx,
        &mut resources,
        &mut Shadows::default(),
        &moved,
        1.0 / k,
    );
    ctx.pop_layer();
    ctx.flush();
    let mut small = Pixmap::new(w, h);
    ctx.render(&mut small, &mut resources);
    let (fw, fh) = (
        (area.width().ceil() as u16).max(1),
        (area.height().ceil() as u16).max(1),
    );
    let mut ctx = RenderContext::new(fw, fh);
    laid(
        &mut ctx,
        &Arc::new(small),
        Affine::scale(k),
        ImageQuality::Medium,
        1.0,
    );
    ctx.fill_rect(&Rect::new(0.0, 0.0, fw as f64, fh as f64));
    ctx.flush();
    let mut full = Pixmap::new(fw, fh);
    ctx.render(&mut full, &mut resources);
    (Arc::new(full), area)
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
                // The shadow is black: its colour is how dark it is.
                laid(
                    ctx,
                    &sprite,
                    Affine::translate(area.origin().to_vec2()) * Affine::scale(SHADOW_SCALE),
                    ImageQuality::Medium,
                    color.opacity(),
                );
                ctx.fill_rect(&area);
                ctx.reset_paint_transform();
            }
            Item::Graded { path, blend } => {
                ctx.set_transform(transform);
                let stops: Vec<_> = blend.colors.iter().map(|c| paint_of(*c)).collect();
                let gradient = if blend.radial {
                    Gradient::new_radial(blend.from, blend.from.distance(blend.to) as f32)
                } else {
                    Gradient::new_linear(blend.from, blend.to)
                };
                ctx.set_paint(gradient.with_stops(stops.as_slice()));
                ctx.fill_path(path);
            }
            Item::Picture { image, path, rect } => {
                let (w, h) = (image.width() as f64, image.height() as f64);
                let k = (rect.width() / w).max(rect.height() / h);
                let corner = rect.center() - Vec2::new(w * k, h * k) / 2.0;
                ctx.set_transform(transform);
                laid(
                    ctx,
                    image,
                    Affine::translate(corner.to_vec2()) * Affine::scale(k),
                    ImageQuality::Medium,
                    1.0,
                );
                ctx.fill_path(path);
                ctx.reset_paint_transform();
            }
            Item::Glow {
                sprite,
                area,
                opacity,
            } => {
                ctx.set_transform(transform);
                // A blur has no edges for nearest sampling to step on.
                laid(
                    ctx,
                    sprite,
                    Affine::translate(area.origin().to_vec2()),
                    ImageQuality::Low,
                    *opacity,
                );
                ctx.fill_rect(area);
                ctx.reset_paint_transform();
            }
            Item::Ground(spec) => crate::ground::paint(ctx, spec, transform),
            Item::Vector { art, drawn } => crate::vector::paint(ctx, art, transform, *drawn),
            Item::Warped {
                image,
                rect,
                outline,
                turn,
                alpha,
            } => {
                ctx.set_transform(transform);
                ctx.push_clip_layer(outline);
                warped(ctx, image, *rect, turn, *alpha);
                ctx.pop_layer();
            }
            Item::Word {
                word,
                offset,
                color,
                ..
            } => {
                for run in &word.runs {
                    let own = run.ink.map_or(*color, |c| c.fade(color.opacity()));
                    ctx.set_paint(paint_of(own));
                    let lean = (run.slant as f64).to_radians().tan();
                    let baseline = run.glyphs.first().map_or(0.0, |g| g.y as f64);
                    ctx.set_transform(
                        transform
                            * Affine::translate(*offset)
                            * Affine::new([1.0, 0.0, -lean, 1.0, lean * baseline, 0.0]),
                    );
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
            Item::Stroke {
                path,
                color,
                width,
                flat_end,
            } => {
                ctx.set_transform(transform);
                ctx.set_paint(paint_of(*color));
                let end = if *flat_end { Cap::Butt } else { Cap::Round };
                ctx.set_stroke(
                    Stroke::new(*width)
                        .with_join(Join::Round)
                        .with_start_cap(Cap::Round)
                        .with_end_cap(end),
                );
                ctx.stroke_path(path);
            }
            Item::Clip(rect) => {
                ctx.set_transform(transform);
                ctx.push_clip_layer(&rect.to_path(0.05));
                stack.push((transform, true));
            }
            Item::ClipPath(path) => {
                ctx.set_transform(transform);
                ctx.push_clip_layer(path);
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
            Item::Clip(_) | Item::ClipPath(_) => {
                stack.push((transform, clip, opacity));
                let r = transform.transform_rect_bbox(box_of(item));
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

fn box_of(item: &Item) -> Rect {
    match item {
        Item::ClipPath(path) => path.bounding_box(),
        Item::Clip(rect) => *rect,
        _ => Rect::ZERO,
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
            Item::Stroke { path, .. }
            | Item::Graded { path, .. }
            | Item::Picture { path, .. }
            | Item::ClipPath(path) => path.bounding_box(),
            Item::Glow { area, .. } => *area,
            Item::Ground(spec) => spec.area,
            Item::Vector { art, .. } => art.bounds,
            Item::Warped { outline, .. } => outline.bounding_box(),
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
            Item::Stroke {
                path, color, width, ..
            } => {
                let r = transform.transform_rect_bbox(path.bounding_box());
                (q(r.x0), q(r.y0), q(r.x1), q(r.y1), q(*width), opaque(color)).hash(&mut h);
            }
            Item::Graded { path, .. } | Item::Picture { path, .. } => {
                let r = transform.transform_rect_bbox(path.bounding_box());
                let shown = (fade * 255.0).round() as i64;
                (q(r.x0), q(r.y0), q(r.x1), q(r.y1), shown).hash(&mut h);
            }
            Item::Glow { area, opacity, .. } => {
                let r = transform.transform_rect_bbox(*area);
                let shown = (fade * opacity * 255.0).round() as i64;
                (q(r.x0), q(r.y0), q(r.x1), q(r.y1), shown).hash(&mut h);
            }
            Item::Ground(spec) => {
                let r = transform.transform_rect_bbox(spec.area);
                let shown = (fade * spec.opacity * 255.0).round() as i64;
                let frame = if spec.moving() { spec.frame } else { 0 };
                (q(r.x0), q(r.y0), q(r.x1), q(r.y1), shown, frame).hash(&mut h);
            }
            Item::Warped {
                outline,
                turn,
                alpha,
                ..
            } => {
                let r = transform.transform_rect_bbox(outline.bounding_box());
                let shown = (fade * alpha * 255.0).round() as i64;
                let tilt = (q(turn.tilt[0]), q(turn.tilt[1]));
                (q(r.x0), q(r.y0), q(r.x1), q(r.y1), shown, tilt).hash(&mut h);
            }
            Item::Vector { art, drawn } => {
                let r = transform.transform_rect_bbox(art.bounds);
                let shown = (
                    (fade * 255.0).round() as i64,
                    (drawn * 255.0).round() as i64,
                );
                (q(r.x0), q(r.y0), q(r.x1), q(r.y1), shown).hash(&mut h);
            }
            Item::Clip(_) | Item::ClipPath(_) => {
                let r = transform.transform_rect_bbox(box_of(item));
                (q(r.x0), q(r.y0), q(r.x1), q(r.y1)).hash(&mut h);
            }
            Item::Group { .. } | Item::Pop => {}
        }
    });
    h.finish()
}
