use std::path::Path;

use vello_cpu::color::AlphaColor;
use vello_cpu::kurbo::{
    Affine, BezPath, Cap, Join, ParamCurve, ParamCurveArclen, PathSeg, Point, Rect, Stroke, Vec2,
};
use vello_cpu::peniko::{Fill, Gradient};
use vello_cpu::RenderContext;

use crate::look::Color;
use crate::Error;

/// A logo is a few dozen shapes; past these it's an illustration or a
/// drawing exported badly.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SHAPES: usize = 4000;
const STOPS: usize = 8;
const NONE: Color = Color {
    r: 0,
    g: 0,
    b: 0,
    a: 0,
};

#[derive(Clone, Debug)]
pub(crate) enum Ink {
    Solid(Color),
    Blend {
        from: Point,
        to: Point,
        radial: bool,
        colors: Vec<Color>,
    },
}

impl Ink {
    fn moved(&self, by: Affine) -> Ink {
        match self {
            Ink::Solid(c) => Ink::Solid(*c),
            Ink::Blend {
                from,
                to,
                radial,
                colors,
            } => Ink::Blend {
                from: by * *from,
                to: by * *to,
                radial: *radial,
                colors: colors.clone(),
            },
        }
    }

    fn average(&self) -> Color {
        match self {
            Ink::Solid(c) => *c,
            Ink::Blend { colors, .. } => {
                let (first, last) = (colors.first(), colors.last());
                match (first, last) {
                    (Some(a), Some(b)) => a.mix(*b, 0.5),
                    _ => NONE,
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Piece {
    path: BezPath,
    fill: Option<Ink>,
    even_odd: bool,
    stroke: Option<(Ink, f64)>,
    segments: Vec<(PathSeg, f64)>,
    length: f64,
}

/// An SVG's shapes, in its own units until `placed` puts them in a box.
#[derive(Clone, Debug)]
pub(crate) struct Vector {
    pieces: Vec<Piece>,
    pub bounds: Rect,
    trace_width: f64,
}

pub(crate) fn load(path: &Path) -> Result<Vector, Error> {
    let fail = |why: String| {
        Error::Invalid(format!(
            "couldn't read the picture {}: {why}",
            path.display()
        ))
    };
    let size = std::fs::metadata(path)
        .map_err(|e| fail(e.to_string()))?
        .len();
    if size > MAX_BYTES {
        return Err(fail("an SVG is at most 8 MB".into()));
    }
    let bytes = std::fs::read(path).map_err(|e| fail(e.to_string()))?;
    read(&bytes).map_err(fail)
}

fn read(bytes: &[u8]) -> Result<Vector, String> {
    // Pictures inside an SVG could name any file on this computer.
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default(), &resolvers)
        .map_err(|e| e.to_string())?;
    let mut pieces = Vec::new();
    gather(tree.root(), 1.0, &mut pieces)?;
    if pieces.is_empty() {
        return Err("it has no shapes: text in an SVG is read only as outlines".into());
    }
    let size = tree.size();
    Ok(Vector {
        pieces,
        bounds: Rect::new(0.0, 0.0, size.width() as f64, size.height() as f64),
        trace_width: 1.0,
    })
}

fn gather(group: &usvg::Group, opacity: f64, out: &mut Vec<Piece>) -> Result<(), String> {
    let opacity = opacity * group.opacity().get() as f64;
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => gather(g, opacity, out)?,
            usvg::Node::Path(p) if p.is_visible() => {
                if out.len() >= MAX_SHAPES {
                    return Err(format!("it has over {MAX_SHAPES} shapes: a logo has fewer"));
                }
                let at = affine(p.abs_transform());
                let path = at * outline(p.data());
                let fill = p
                    .fill()
                    .and_then(|f| ink(f.paint(), f.opacity().get() as f64 * opacity, at));
                let even_odd = p
                    .fill()
                    .is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd);
                let stroke = p.stroke().and_then(|s| {
                    let width = s.width().get() as f64 * at.determinant().abs().sqrt();
                    ink(s.paint(), s.opacity().get() as f64 * opacity, at).map(|i| (i, width))
                });
                if fill.is_some() || stroke.is_some() {
                    out.push(Piece {
                        path,
                        fill,
                        even_odd,
                        stroke,
                        segments: Vec::new(),
                        length: 0.0,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn affine(t: usvg::Transform) -> Affine {
    Affine::new([t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(f64::from))
}

fn outline(data: &usvg::tiny_skia_path::Path) -> BezPath {
    use usvg::tiny_skia_path::PathSegment as S;
    let p = |q: usvg::tiny_skia_path::Point| Point::new(q.x as f64, q.y as f64);
    let mut path = BezPath::new();
    for segment in data.segments() {
        match segment {
            S::MoveTo(a) => path.move_to(p(a)),
            S::LineTo(a) => path.line_to(p(a)),
            S::QuadTo(a, b) => path.quad_to(p(a), p(b)),
            S::CubicTo(a, b, c) => path.curve_to(p(a), p(b), p(c)),
            S::Close => path.close_path(),
        }
    }
    path
}

fn rgba(c: usvg::Color, alpha: f64) -> Color {
    Color {
        r: c.red,
        g: c.green,
        b: c.blue,
        a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    }
}

/// Patterns are drawn as their average: none is known, so mid grey.
fn ink(paint: &usvg::Paint, opacity: f64, at: Affine) -> Option<Ink> {
    let stops = |base: &usvg::BaseGradient| -> Vec<Color> {
        let s = base.stops();
        (0..STOPS)
            .map(|i| {
                let x = i as f32 / (STOPS - 1) as f32;
                let after = s.iter().position(|stop| stop.offset().get() >= x);
                let (a, b) = match after {
                    Some(0) | None if s.is_empty() => return NONE,
                    Some(0) => (&s[0], &s[0]),
                    Some(j) => (&s[j - 1], &s[j]),
                    None => (&s[s.len() - 1], &s[s.len() - 1]),
                };
                let span = b.offset().get() - a.offset().get();
                let k = if span > 1e-6 {
                    ((x - a.offset().get()) / span) as f64
                } else {
                    0.0
                };
                let ca = rgba(a.color(), a.opacity().get() as f64 * opacity);
                let cb = rgba(b.color(), b.opacity().get() as f64 * opacity);
                ca.mix(cb, k)
            })
            .collect()
    };
    let out = match paint {
        usvg::Paint::Color(c) => Ink::Solid(rgba(*c, opacity)),
        usvg::Paint::LinearGradient(g) => {
            let by = at * affine(g.transform());
            Ink::Blend {
                from: by * Point::new(g.x1() as f64, g.y1() as f64),
                to: by * Point::new(g.x2() as f64, g.y2() as f64),
                radial: false,
                colors: stops(g),
            }
        }
        usvg::Paint::RadialGradient(g) => {
            let by = at * affine(g.transform());
            let c = Point::new(g.cx() as f64, g.cy() as f64);
            Ink::Blend {
                from: by * c,
                to: by * (c + Vec2::new(g.r().get() as f64, 0.0)),
                radial: true,
                colors: stops(g),
            }
        }
        usvg::Paint::Pattern(_) => Ink::Solid(Color {
            r: 128,
            g: 128,
            b: 128,
            a: (opacity * 255.0).round() as u8,
        }),
    };
    Some(out).filter(|i| i.average().a > 0 || matches!(i, Ink::Blend { .. }))
}

pub(crate) fn placed(v: &Vector, rect: Rect) -> Vector {
    let (w, h) = (v.bounds.width().max(1e-6), v.bounds.height().max(1e-6));
    let k = (rect.width() / w).min(rect.height() / h);
    let at = Affine::translate(rect.center().to_vec2())
        * Affine::scale(k)
        * Affine::translate(-v.bounds.center().to_vec2());
    let pieces = v
        .pieces
        .iter()
        .map(|p| {
            let path = at * p.path.clone();
            let segments: Vec<(PathSeg, f64)> =
                path.segments().map(|s| (s, s.arclen(0.05))).collect();
            Piece {
                length: segments.iter().map(|(_, l)| l).sum(),
                segments,
                fill: p.fill.as_ref().map(|i| i.moved(at)),
                stroke: p.stroke.as_ref().map(|(i, w)| (i.moved(at), w * k)),
                even_odd: p.even_odd,
                path,
            }
        })
        .collect();
    Vector {
        pieces,
        bounds: at.transform_rect_bbox(v.bounds),
        trace_width: (rect.width().min(rect.height()) / 160.0).clamp(1.5, 6.0),
    }
}

pub(crate) fn tinted(v: &Vector, tint: Color) -> Vector {
    let one = |i: &Ink| Ink::Solid(tint.fade(i.average().opacity()));
    Vector {
        pieces: v
            .pieces
            .iter()
            .map(|p| Piece {
                fill: p.fill.as_ref().map(one),
                stroke: p.stroke.as_ref().map(|(i, w)| (one(i), *w)),
                ..p.clone()
            })
            .collect(),
        ..v.clone()
    }
}

fn set_ink(ctx: &mut RenderContext, ink: &Ink, alpha: f64) {
    let paint = |c: &Color| {
        let c = c.fade(c.opacity() * alpha);
        AlphaColor::from_rgba8(c.r, c.g, c.b, c.a)
    };
    match ink {
        Ink::Solid(c) => ctx.set_paint(paint(c)),
        Ink::Blend {
            from,
            to,
            radial,
            colors,
        } => {
            let stops: Vec<_> = colors.iter().map(paint).collect();
            let gradient = if *radial {
                Gradient::new_radial(*from, from.distance(*to) as f32)
            } else {
                Gradient::new_linear(*from, *to)
            };
            ctx.set_paint(gradient.with_stops(stops.as_slice()));
        }
    }
}

pub(crate) fn paint(ctx: &mut RenderContext, v: &Vector, transform: Affine, drawn: f64) {
    ctx.set_transform(transform);
    let filled = ((drawn - 0.45) / 0.55).clamp(0.0, 1.0);
    let traced = (drawn / 0.7).clamp(0.0, 1.0);
    for p in &v.pieces {
        if let Some(ink) = &p.fill {
            if filled > 0.0 {
                ctx.set_fill_rule(if p.even_odd {
                    Fill::EvenOdd
                } else {
                    Fill::NonZero
                });
                set_ink(ctx, ink, filled);
                ctx.fill_path(&p.path);
            }
        }
        if let Some((ink, width)) = &p.stroke {
            set_ink(ctx, ink, filled);
            ctx.set_stroke(
                Stroke::new(*width)
                    .with_join(Join::Round)
                    .with_caps(Cap::Round),
            );
            ctx.stroke_path(&p.path);
        }
        if filled < 1.0 {
            let Some(ink) = p.fill.as_ref().or(p.stroke.as_ref().map(|(i, _)| i)) else {
                continue;
            };
            let shown = if traced >= 1.0 {
                p.path.clone()
            } else {
                trimmed(&p.segments, p.length * traced)
            };
            set_ink(ctx, &Ink::Solid(ink.average()), 1.0 - filled);
            ctx.set_stroke(
                Stroke::new(v.trace_width)
                    .with_join(Join::Round)
                    .with_caps(Cap::Round),
            );
            ctx.stroke_path(&shown);
        }
    }
    ctx.set_fill_rule(Fill::NonZero);
}

fn trimmed(segments: &[(PathSeg, f64)], reach: f64) -> BezPath {
    let mut left = reach;
    let mut kept = Vec::new();
    for (seg, length) in segments {
        if left <= 0.0 {
            break;
        }
        kept.push(if *length <= left {
            *seg
        } else {
            seg.subsegment(0.0..seg.inv_arclen(left, 0.05))
        });
        left -= length;
    }
    BezPath::from_path_segments(kept.into_iter())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vello_cpu::kurbo::Shape as _;

    const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
      <defs><linearGradient id="g"><stop offset="0" stop-color="#ff0000"/><stop offset="1" stop-color="#0000ff"/></linearGradient></defs>
      <rect x="0" y="0" width="100" height="100" fill="#00ff00"/>
      <path d="M110 0 H200 V100 H110 Z M130 20 H180 V80 H130 Z" fill="url(#g)" fill-rule="evenodd"/>
      <image href="C:/secret.png" width="10" height="10"/>
      <text x="0" y="50">gone</text>
    </svg>"##;

    #[test]
    fn an_svg_is_read_as_shapes_with_their_colours_and_rules() {
        let v = read(LOGO.as_bytes()).unwrap();
        assert_eq!(v.pieces.len(), 2, "the picture and the text are left out");
        assert!(
            matches!(v.pieces[0].fill, Some(Ink::Solid(c)) if c == Color { r: 0, g: 255, b: 0, a: 255 })
        );
        let Some(Ink::Blend { colors, .. }) = &v.pieces[1].fill else {
            panic!("{:?}", v.pieces[1].fill)
        };
        assert_eq!((colors[0].r, colors[STOPS - 1].b), (255, 255));
        assert!(v.pieces[1].even_odd);
        assert_eq!(v.bounds, Rect::new(0.0, 0.0, 200.0, 100.0));
    }

    #[test]
    fn an_svg_is_fitted_into_its_box_and_centred() {
        let v = placed(
            &read(LOGO.as_bytes()).unwrap(),
            Rect::new(0.0, 0.0, 100.0, 100.0),
        );
        assert_eq!(v.bounds, Rect::new(0.0, 25.0, 100.0, 75.0));
        let green = v.pieces[0].path.bounding_box();
        assert!((green.width() - 50.0).abs() < 1e-6, "{green:?}");
    }

    #[test]
    fn what_isnt_an_svg_of_shapes_is_refused() {
        assert!(read(b"not svg").is_err());
        let empty = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><text>hi</text></svg>"#;
        assert!(read(empty.as_bytes()).unwrap_err().contains("outlines"));
    }
}
