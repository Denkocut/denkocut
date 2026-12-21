//! Nodes, icons, links and rows are written short. Here they're worked out
//! into the plain parts `drawing.rs` builds: where each sits, how big it is
//! and when it comes in.

use std::collections::HashMap;

use vello_cpu::kurbo::{Affine, BezPath, Point, Rect, Vec2};

use super::drawing::{
    color, copies, face, invalid, sane, seconds, styled, svg, Bend, Drawing, Enter, Font,
    NodeShape, Pal, Part, Side, Step,
};
use super::icon::icon;
use super::Kit;
use crate::look::Color;
use crate::text::{Align, Fonts, Style};
use crate::Error;

const GAP: f64 = 64.0;
const CLEAR: f64 = 14.0;
const EVERY: f64 = 0.15;
const LEAD: f64 = 0.3;
const TINT: f64 = 0.18;
const SPREAD: f64 = 30.0;
const NEXT_TO: f64 = 16.0;
const NODE_SIZE: f64 = 36.0;
const NOTE: f64 = 0.75;
const ICON_SIZE: f64 = 96.0;

/// In canvas units.
pub(super) struct Prim {
    pub part: Part,
    /// A shape worked out here, in place of one the part gives.
    pub outline: Option<BezPath>,
    pub by: Vec2,
    /// What it grows and shrinks about, when that isn't its own middle.
    pub about: Option<Point>,
    /// The middle of the row that turns it in depth; without one, its own.
    pub pivot: Option<Point>,
    /// The part of the drawing it came from, counted from 1.
    pub number: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    Icon,
    Node,
    Link,
    Pack(Axis),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Axis {
    Row,
    Column,
    Grid,
}

fn kind(part: &Part) -> Result<Kind, Error> {
    let plain = [
        part.ellipse.is_some(),
        part.line.is_some(),
        part.path.is_some(),
        part.text.is_some(),
        part.image.is_some(),
    ]
    .iter()
    .any(|x| *x);
    let packs = [
        (part.row.is_some(), Axis::Row),
        (part.column.is_some(), Axis::Column),
        (part.grid.is_some(), Axis::Grid),
    ];
    let pack: Vec<Axis> = packs.iter().filter(|p| p.0).map(|p| p.1).collect();
    let rect = part.rect.is_some();
    let found = match (
        part.node.is_some(),
        part.icon.is_some(),
        part.link.is_some(),
        pack.as_slice(),
    ) {
        (true, _, false, []) if !plain => Kind::Node,
        (false, true, false, []) if !plain && !rect => Kind::Icon,
        (false, false, true, []) if !plain && !rect => Kind::Link,
        (false, false, false, [axis]) if !plain && !rect => Kind::Pack(*axis),
        (false, false, false, []) => Kind::Plain,
        _ => return Err(invalid(super::drawing::KINDS)),
    };
    let misplaced = [
        (
            found != Kind::Node && (!part.note.is_empty() || part.shape.is_some()),
            "note and shape go on a node",
        ),
        (
            found != Kind::Link && part.bend.is_some(),
            "bend goes on a link",
        ),
        (
            found != Kind::Pack(Axis::Grid) && part.columns.is_some(),
            "columns goes on a grid",
        ),
        (
            !matches!(found, Kind::Pack(_)) && part.every.is_some(),
            "every goes on a row, column or grid",
        ),
        (
            !matches!(found, Kind::Pack(_) | Kind::Link)
                && part.gap.is_some()
                && part.next_to.is_empty(),
            "gap goes on a link, a row, column or grid, or a part with next_to",
        ),
        (
            matches!(found, Kind::Pack(_) | Kind::Link) && !part.next_to.is_empty(),
            "next_to goes on a node, an icon or a plain part",
        ),
        (
            part.side.is_some() && part.next_to.is_empty(),
            "side goes with next_to",
        ),
        (
            !part.next_to.is_empty() && part.xy.is_some(),
            "next_to places it: leave out xy",
        ),
    ];
    if let Some((_, why)) = misplaced.iter().find(|m| m.0) {
        return Err(invalid(*why));
    }
    // What's left once the fields a kind reads are taken away must be nothing.
    let mut rest = Part {
        id: String::new(),
        at: None,
        on: String::new(),
        next_to: String::new(),
        side: None,
        ..part.clone()
    };
    if !part.next_to.is_empty() {
        rest.gap = None;
    }
    let why = match found {
        Kind::Plain => return Ok(found),
        Kind::Pack(_) => {
            (rest.row, rest.column, rest.grid) = (None, None, None);
            (rest.columns, rest.gap, rest.every, rest.xy) = (None, None, None, None);
            rest.tilt = None;
            "a row, column or grid only places its parts: besides them it takes id, xy, gap, columns, tilt, at, on and every"
        }
        Kind::Link => {
            (rest.link, rest.bend, rest.gap, rest.width) = (None, None, None, None);
            (rest.glow, rest.clip, rest.opacity, rest.enter) = (None, None, None, None);
            (rest.arrow, rest.stroke, rest.then) = (false, String::new(), Vec::new());
            "a link takes bend, gap, stroke, width, arrow, glow, clip, opacity, at, on, enter and then: it has no fill or place of its own, and isn't repeated"
        }
        Kind::Icon => {
            (rest.icon, rest.xy, rest.size, rest.repeat) = (None, None, None, None);
            (rest.glow, rest.clip, rest.opacity, rest.enter) = (None, None, None, None);
            (rest.fill, rest.then) = (String::new(), Vec::new());
            "an icon takes xy, size, fill, glow, clip, opacity, at, on, enter, then and repeat: it has a fill, not a stroke"
        }
        Kind::Node => {
            (rest.node, rest.shape, rest.icon, rest.rect) = (None, None, None, None);
            (rest.xy, rest.size, rest.font, rest.wrap) = (None, None, None, None);
            (rest.radius, rest.gradient, rest.width, rest.repeat) = (None, None, None, None);
            (rest.glow, rest.clip, rest.opacity, rest.enter) = (None, None, None, None);
            (rest.note, rest.fill, rest.stroke) = (String::new(), String::new(), String::new());
            (rest.align, rest.weight, rest.spacing, rest.leading) = (None, None, None, None);
            (rest.italic, rest.then) = (false, Vec::new());
            "a node takes note, shape, icon, rect, xy, align, size, font, weight, italic, spacing, leading, wrap, radius, fill, gradient, stroke, width, glow, clip, opacity, at, on, enter, then and repeat"
        }
    };
    if rest != Part::default() {
        return Err(invalid(why));
    }
    Ok(found)
}

fn measured(
    fonts: &mut Fonts,
    text: &str,
    style: &Style,
    wrap: Option<f64>,
    justify: bool,
    k: f64,
) -> Vec2 {
    let wrap = wrap.map(|w| w * k);
    let block = fonts.lay_out_justified(text, style, wrap, Align::Center, &[], justify);
    Vec2::new(block.width, block.height) / k
}

/// Numbers that make no box give an empty one: building the part says what's
/// wrong with them.
fn written(kit: &Kit, part: &Part, k: f64, fonts: &mut Fonts) -> Rect {
    let found = if let Some([x, y, w, h]) = part.rect.or(part.ellipse) {
        Rect::new(x, y, x + w, y + h)
    } else if let Some(points) = &part.line {
        let mut all = points.iter().map(|[x, y]| Rect::new(*x, *y, *x, *y));
        let first = all.next().unwrap_or(Rect::ZERO);
        all.fold(first, |r, p| r.union(p))
    } else if let Some(data) = &part.path {
        BezPath::from_svg(data).map_or(Rect::ZERO, |p| {
            use vello_cpu::kurbo::Shape;
            p.bounding_box()
        })
    } else if let Some(text) = &part.text {
        let size = part.size.unwrap_or(40.0);
        let font = part
            .font
            .or(part.lang.as_ref().map(|_| Font::Mono))
            .unwrap_or(Font::Text);
        if !(8.0..=600.0).contains(&size) {
            return Rect::ZERO;
        }
        let style = styled(kit, part, font, size, k).unwrap_or_else(|_| face(kit, font, size, k));
        let m = measured(fonts, text.trim(), &style, part.wrap, part.justify, k);
        let [x, y] = part.xy.unwrap_or([0.0, 0.0]);
        let left = match part.align.unwrap_or(Align::Center) {
            Align::Start => x,
            Align::Center => x - m.x / 2.0,
            Align::End => x - m.x,
        };
        Rect::new(left, y - m.y / 2.0, left + m.x, y + m.y / 2.0)
    } else {
        Rect::ZERO
    };
    if sane(&[found.x0, found.y0, found.x1, found.y1]) {
        found
    } else {
        Rect::ZERO
    }
}

#[derive(Clone, Copy)]
struct Fit {
    size: Vec2,
    label: Vec2,
    note: Vec2,
    /// Its icon's side; 0 without one.
    icon: f64,
    /// Its words' size: the rest is measured in it.
    s: f64,
}

impl Fit {
    fn gaps(&self) -> (f64, f64) {
        let after_icon = if self.icon > 0.0 && (self.label.y > 0.0 || self.note.y > 0.0) {
            0.35 * self.s
        } else {
            0.0
        };
        let after_label = if self.label.y > 0.0 && self.note.y > 0.0 {
            0.2 * self.s
        } else {
            0.0
        };
        (after_icon, after_label)
    }

    fn stack(&self) -> f64 {
        let (a, b) = self.gaps();
        self.icon + a + self.label.y + b + self.note.y
    }
}

/// Never under the smallest text the checks allow on a 1080-line canvas,
/// nor over the label.
fn note_size(s: f64) -> f64 {
    (NOTE * s).max(27.0).min(s)
}

/// A window's title bar, a cylinder's rim: how tall, for words of size `s`.
fn bar(s: f64) -> f64 {
    0.9 * s
}
fn rim(s: f64) -> f64 {
    0.42 * s
}

fn node_fit(kit: &Kit, part: &Part, k: f64, fonts: &mut Fonts) -> Result<Fit, Error> {
    let label = part.node.as_deref().unwrap_or("").trim();
    let note = part.note.trim();
    if label.is_empty() && part.icon.is_none() {
        return Err(invalid("a node has words, an icon or both"));
    }
    let s = part.size.unwrap_or(NODE_SIZE);
    if !(8.0..=600.0).contains(&s) {
        return Err(invalid("size is 8 to 600"));
    }
    if part.wrap.is_some_and(|w| !w.is_finite() || w < s) {
        return Err(invalid("wrap is a width, at least the text's size"));
    }
    let shape = part.shape.unwrap_or(NodeShape::Box);
    let font = part.font.unwrap_or(Font::Text);
    let mut words = |text: &str, style: Style| {
        if text.is_empty() {
            Vec2::ZERO
        } else {
            measured(fonts, text, &style, part.wrap, false, k)
        }
    };
    let mut fit = Fit {
        size: Vec2::ZERO,
        label: words(label, styled(kit, part, font, s, k)?),
        note: words(note, face(kit, Font::Text, note_size(s), k)),
        icon: match (&part.icon, shape) {
            (None, _) => 0.0,
            (Some(_), NodeShape::None) => 3.0 * s,
            (Some(_), _) => 1.7 * s,
        },
        s,
    };
    let (w, h) = (fit.icon.max(fit.label.x).max(fit.note.x), fit.stack());
    fit.size = match shape {
        NodeShape::Box => Vec2::new(w + 2.0 * s, h + 1.5 * s),
        NodeShape::Pill => Vec2::new(w + 2.6 * s, h + 1.3 * s),
        NodeShape::Circle => {
            let d = w.max(h) + 1.6 * s;
            Vec2::new(d, d)
        }
        NodeShape::Window => Vec2::new(w + 2.0 * s, h + 1.4 * s + bar(s)),
        NodeShape::Cylinder => Vec2::new(w + 2.0 * s, h + 1.2 * s + 2.5 * rim(s)),
        NodeShape::Message | NodeShape::Reply => Vec2::new(w + 2.0 * s, h + 1.4 * s),
        NodeShape::None => Vec2::new(w, h),
    };
    if let Some([x, y, w, h]) = part.rect {
        if !sane(&[x, y, w, h]) || w <= 0.0 || h <= 0.0 {
            return Err(invalid(
                "a rect is x, y, width and height, with a width and a height above 0",
            ));
        }
        fit.size = Vec2::new(w, h);
    }
    Ok(fit)
}

fn ratio(a: Color, b: Color) -> f64 {
    let (a, b) = (a.luminance(), b.luminance());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn faded(name: &str, share: f64) -> String {
    let name = name.trim();
    if name.is_empty() {
        return String::new();
    }
    match name.split_once('/') {
        // A strength that isn't a number is reported when the part is built.
        Some((base, percent)) => match percent.trim().parse::<f64>() {
            Ok(p) => format!("{}/{}", base.trim(), p * share),
            Err(_) => name.to_string(),
        },
        None => format!("{name}/{}", 100.0 * share),
    }
}

/// A part's steps for one of the plain parts it's made of: `takes` copies
/// over what that one can change besides opacity, place and size.
fn steps(then: &[Step], takes: impl Fn(&Step, &mut Step)) -> Vec<Step> {
    then.iter()
        .filter_map(|s| {
            let mut out = Step {
                at: s.at,
                on: s.on.clone(),
                over: s.over,
                opacity: s.opacity,
                by: s.by,
                along: s.along.clone(),
                scale: s.scale,
                tilt: s.tilt,
                ..Step::default()
            };
            takes(s, &mut out);
            let changes = out.opacity.is_some()
                || out.by.is_some()
                || !out.along.is_empty()
                || out.scale.is_some()
                || out.tilt.is_some()
                || out.draw.is_some()
                || !out.fill.is_empty()
                || !out.stroke.is_empty();
            changes.then_some(out)
        })
        .collect()
}

type Made = (Part, Option<BezPath>);

/// `ink_of` is the colour a step changes the icon to.
fn icon_parts(
    name: &str,
    centre: Point,
    side: f64,
    ink: &str,
    base: &Part,
    then: &[Step],
    ink_of: impl Fn(&Step) -> &str,
) -> Result<Vec<Made>, Error> {
    let found = icon(name)?;
    let at = Affine::translate(centre.to_vec2() - Vec2::new(side, side) / 2.0)
        * Affine::scale(side / 256.0);
    let tint = Part {
        fill: faded(ink, TINT),
        then: steps(then, |s, o| o.fill = faded(ink_of(s), TINT)),
        ..base.clone()
    };
    let line = Part {
        fill: ink.to_string(),
        then: steps(then, |s, o| o.fill = ink_of(s).to_string()),
        ..base.clone()
    };
    Ok(vec![
        (tint, Some(at * &*found.tint)),
        (line, Some(at * &*found.outline)),
    ])
}

fn node_parts(pal: &Pal, part: &Part, c: Point, fit: &Fit, size: Vec2) -> Result<Vec<Made>, Error> {
    let s = fit.s;
    let shape = part.shape.unwrap_or(NodeShape::Box);
    let enter = match part.enter {
        Some(Enter::Type) => {
            return Err(invalid(
                "a node fades, rises, pops, draws or cuts in: only text types",
            ))
        }
        e => e.unwrap_or(Enter::Rise),
    };
    // Words and filled shapes have no outline to draw on.
    let soft = if enter == Enter::Draw {
        Enter::Fade
    } else {
        enter
    };
    let base = |enter: Enter| Part {
        at: part.at,
        on: part.on.clone(),
        opacity: part.opacity,
        clip: part.clip.clone(),
        enter: Some(enter),
        ..Part::default()
    };
    let (fill, stroke) = match (part.fill.is_empty(), part.gradient.is_some()) {
        (true, false) if shape == NodeShape::Reply => ("accent".to_string(), part.stroke.clone()),
        (true, false) if part.stroke.is_empty() => ("surface".to_string(), "muted/50".to_string()),
        (true, false) => ("surface".to_string(), part.stroke.clone()),
        (false, true) => return Err(invalid("give a fill or a gradient, not both")),
        _ => (part.fill.clone(), part.stroke.clone()),
    };
    let fill = if part.gradient.is_some() {
        String::new()
    } else {
        fill
    };
    let line = if stroke.is_empty() {
        "muted/50".to_string()
    } else {
        stroke.clone()
    };
    let (x0, y0) = (c.x - size.x / 2.0, c.y - size.y / 2.0);
    let (x1, y1) = (c.x + size.x / 2.0, c.y + size.y / 2.0);
    let body = |outline: Part| Part {
        fill: fill.clone(),
        gradient: part.gradient.clone(),
        stroke: stroke.clone(),
        width: part.width.or(Some(3.0)),
        glow: part.glow.clone(),
        then: steps(&part.then, |s, o| {
            o.fill = s.fill.clone();
            o.stroke = s.stroke.clone();
            o.draw = s.draw;
        }),
        ..outline
    };
    let trim = |outline: Part| Part {
        stroke: line.clone(),
        width: part.width.or(Some(3.0)),
        then: steps(&part.then, |s, o| {
            o.stroke = s.stroke.clone();
            o.draw = s.draw;
        }),
        ..outline
    };
    let whole = Some([x0, y0, size.x, size.y]);
    let mut made: Vec<Made> = Vec::new();
    let (mut top, mut bottom) = (y0, y1);
    match shape {
        NodeShape::Box | NodeShape::Pill => {
            let radius = match shape {
                NodeShape::Pill => size.y / 2.0,
                _ => part.radius.unwrap_or(0.45 * s),
            };
            made.push((
                body(Part {
                    rect: whole,
                    radius: Some(radius),
                    ..base(enter)
                }),
                None,
            ));
        }
        NodeShape::Circle => made.push((
            body(Part {
                ellipse: whole,
                ..base(enter)
            }),
            None,
        )),
        NodeShape::Window => {
            let under = y0 + bar(s);
            made.push((
                body(Part {
                    rect: whole,
                    radius: Some(part.radius.unwrap_or(0.4 * s)),
                    ..base(enter)
                }),
                None,
            ));
            made.push((
                trim(Part {
                    line: Some(vec![[x0, under], [x1, under]]),
                    ..base(enter)
                }),
                None,
            ));
            let d = 0.26 * s;
            for i in 0..3 {
                let x = x0 + 0.5 * s + 0.44 * s * i as f64;
                made.push((
                    Part {
                        ellipse: Some([x, y0 + (bar(s) - d) / 2.0, d, d]),
                        fill: line.clone(),
                        then: steps(&part.then, |s, o| o.fill = s.stroke.clone()),
                        ..base(soft)
                    },
                    None,
                ));
            }
            top = under;
        }
        NodeShape::Cylinder => {
            let (rx, ry) = (size.x / 2.0, rim(s));
            let (cap, foot) = (y0 + ry, y1 - ry);
            made.push((
                body(Part {
                    path: Some(format!(
                        "M {x0} {cap} A {rx} {ry} 0 0 1 {x1} {cap} L {x1} {foot} A {rx} {ry} 0 0 1 {x0} {foot} Z"
                    )),
                    ..base(enter)
                }),
                None,
            ));
            made.push((
                trim(Part {
                    path: Some(format!("M {x0} {cap} A {rx} {ry} 0 0 0 {x1} {cap}")),
                    ..base(enter)
                }),
                None,
            ));
            top = y0 + 2.0 * ry;
            bottom = y1 - 0.5 * ry;
        }
        NodeShape::Message | NodeShape::Reply => made.push((
            body(Part {
                path: Some(bubble(
                    Rect::new(x0, y0, x1, y1),
                    part.radius.unwrap_or(0.9 * s),
                    0.6 * s,
                    shape == NodeShape::Reply,
                )),
                ..base(enter)
            }),
            None,
        )),
        NodeShape::None => {}
    }

    let behind = color(pal, &fill)?.filter(|c| c.opacity() >= 0.5);
    let look = &pal.kit.look;
    let flipped = behind.is_some_and(|bg| ratio(look.surface.opaque(), bg) > ratio(look.ink, bg));
    let (ink, quiet) = if flipped {
        ("surface", "surface/75")
    } else {
        ("ink", "muted")
    };
    let (after_icon, after_label) = fit.gaps();
    let mut y = (top + bottom - fit.stack()) / 2.0;
    if let Some(name) = &part.icon {
        let centre = Point::new(c.x, y + fit.icon / 2.0);
        let drawn = if stroke.is_empty() || shape != NodeShape::None {
            ink
        } else {
            stroke.as_str()
        };
        made.extend(icon_parts(
            name,
            centre,
            fit.icon,
            drawn,
            &base(soft),
            &part.then,
            |s| s.stroke.as_str(),
        )?);
        y += fit.icon + after_icon;
    }
    let chat = matches!(shape, NodeShape::Message | NodeShape::Reply);
    let words = |text: &str, middle: f64, size: f64, font: Option<Font>, fill: &str| Part {
        text: Some(text.to_string()),
        xy: Some([if chat { x0 + s } else { c.x }, middle]),
        align: chat.then_some(Align::Start),
        size: Some(size),
        font,
        wrap: part.wrap,
        fill: fill.to_string(),
        then: steps(&part.then, |_, _| {}),
        ..base(soft)
    };
    let label = part.node.as_deref().unwrap_or("").trim();
    if !label.is_empty() {
        let middle = y + fit.label.y / 2.0;
        made.push((
            Part {
                weight: part.weight,
                italic: part.italic,
                spacing: part.spacing,
                leading: part.leading,
                ..words(label, middle, s, part.font, ink)
            },
            None,
        ));
    }
    y += fit.label.y + after_label;
    let note = part.note.trim();
    if !note.is_empty() {
        let middle = y + fit.note.y / 2.0;
        made.push((words(note, middle, note_size(s), None, quiet), None));
    }
    Ok(made)
}

fn bubble(r: Rect, radius: f64, tail: f64, right: bool) -> String {
    let radius = radius
        .min(r.height() / 2.0)
        .min((r.height() - 1.2 * tail).max(0.0));
    let x = |v: f64| if right { r.x0 + r.x1 - v } else { v };
    let sweep = if right { 0 } else { 1 };
    let (x0, y0, x1, y1, q) = (r.x0, r.y0, r.x1, r.y1, radius);
    format!(
        "M {} {y0} L {} {y0} A {q} {q} 0 0 {sweep} {} {} L {} {} A {q} {q} 0 0 {sweep} {} {y1} \
         L {} {y1} C {} {y1} {} {y1} {} {y1} C {} {} {} {} {} {} L {} {} A {q} {q} 0 0 {sweep} {} {y0} Z",
        x(x0 + q),
        x(x1 - q),
        x(x1),
        y0 + q,
        x(x1),
        y1 - q,
        x(x1 - q),
        x(x0 + 1.6 * tail),
        x(x0 + 0.7 * tail),
        x(x0 + 0.1 * tail),
        x(x0 - 0.55 * tail),
        x(x0 - 0.05 * tail),
        y1 - 0.25 * tail,
        x(x0),
        y1 - 0.7 * tail,
        x(x0),
        y1 - 1.2 * tail,
        x(x0),
        y0 + q,
        x(x0 + q),
    )
}

/// Which way a link from `a` to `b` runs: across (or down), and forward
/// (right or down) or back. It crosses the wider of the gaps between them.
fn heading(a: Rect, b: Rect) -> (bool, bool) {
    let across = (b.x0 - a.x1).max(a.x0 - b.x1) >= (b.y0 - a.y1).max(a.y0 - b.y1);
    let forward = if across {
        b.center().x >= a.center().x
    } else {
        b.center().y >= a.center().y
    };
    (across, forward)
}

/// From the edge of `a` to the edge of `b`, arriving `shift` along that
/// edge from its middle.
fn route(a: Rect, b: Rect, bend: Bend, clear: f64, shift: f64) -> Option<BezPath> {
    let (across, forward) = heading(a, b);
    // Worked along the way it runs: (far, side) is (x, y) going across.
    let turned = |r: Rect| {
        if across {
            (r.x0, r.x1, r.center().y)
        } else {
            (r.y0, r.y1, r.center().x)
        }
    };
    let point = |far: f64, side: f64| {
        if across {
            Point::new(far, side)
        } else {
            Point::new(side, far)
        }
    };
    let ((a0, a1, a_side), (b0, b1, b_side)) = (turned(a), turned(b));
    let b_side = b_side + shift;
    let (from, to, way) = if forward {
        (a1 + clear, b0 - clear, 1.0)
    } else {
        (a0 - clear, b1 + clear, -1.0)
    };
    if (to - from) * way < 1.0 {
        return None;
    }
    let (p, q) = (point(from, a_side), point(to, b_side));
    let mid = (from + to) / 2.0;
    let turn = b_side - a_side;
    let mut path = BezPath::new();
    path.move_to(p);
    match bend {
        Bend::Curve => path.curve_to(point(mid, a_side), point(mid, b_side), q),
        Bend::Elbow if turn.abs() >= 1.0 => {
            let r = 18.0_f64.min(turn.abs() / 2.0).min((mid - from).abs());
            let side = turn.signum();
            path.line_to(point(mid - way * r, a_side));
            path.quad_to(point(mid, a_side), point(mid, a_side + side * r));
            path.line_to(point(mid, b_side - side * r));
            path.quad_to(point(mid, b_side), point(mid + way * r, b_side));
            path.line_to(q);
        }
        Bend::Straight | Bend::Elbow => path.line_to(q),
    }
    Some(path)
}

fn mark(i: usize, members: &[Vec<usize>], named: &mut [bool]) {
    named[i] = true;
    for m in &members[i] {
        mark(*m, members, named);
    }
}

struct Layout<'a> {
    parts: &'a [Part],
    kinds: &'a [Kind],
    members: &'a [Vec<usize>],
    sizes: Vec<Vec2>,
    centres: Vec<Point>,
}

impl Layout<'_> {
    fn gap(&self, i: usize) -> f64 {
        self.parts[i].gap.unwrap_or(GAP)
    }

    fn columns(&self, i: usize) -> usize {
        let n = self.members[i].len();
        let square = (n as f64).sqrt().ceil() as usize;
        self.parts[i]
            .columns
            .map_or(square, |c| c as usize)
            .clamp(1, n.max(1))
    }

    fn measure(&mut self, i: usize) {
        let Kind::Pack(axis) = self.kinds[i] else {
            return;
        };
        let members = self.members[i].clone();
        for m in &members {
            self.measure(*m);
        }
        let fitted: Vec<usize> = members
            .iter()
            .copied()
            .filter(|m| self.kinds[*m] == Kind::Node && self.parts[*m].rect.is_none())
            .collect();
        let most = |sizes: &[Vec2], of: &[usize]| {
            of.iter().fold(Vec2::ZERO, |m, i| {
                Vec2::new(m.x.max(sizes[*i].x), m.y.max(sizes[*i].y))
            })
        };
        // Nodes of one shape take one size: a set of cards, not a ragged row.
        let alike: Vec<Vec2> = fitted
            .iter()
            .map(|m| {
                let same: Vec<usize> = fitted
                    .iter()
                    .copied()
                    .filter(|o| {
                        let shape = |i: usize| self.parts[i].shape.unwrap_or(NodeShape::Box);
                        shape(*o) == shape(*m)
                    })
                    .collect();
                most(&self.sizes, &same)
            })
            .collect();
        for (m, shared) in fitted.into_iter().zip(alike) {
            self.sizes[m] = if self.parts[m].shape == Some(NodeShape::Circle) {
                let d = shared.x.max(shared.y);
                Vec2::new(d, d)
            } else {
                shared
            };
        }
        let (gap, n) = (self.gap(i), members.len() as f64);
        let cell = most(&self.sizes, &members);
        let along = |pick: fn(Vec2) -> f64| {
            members.iter().map(|m| pick(self.sizes[*m])).sum::<f64>() + gap * (n - 1.0)
        };
        self.sizes[i] = match axis {
            Axis::Row => Vec2::new(along(|v| v.x), cell.y),
            Axis::Column => Vec2::new(cell.x, along(|v| v.y)),
            Axis::Grid => {
                let cols = self.columns(i) as f64;
                let rows = (n / cols).ceil();
                Vec2::new(
                    cols * cell.x + gap * (cols - 1.0),
                    rows * cell.y + gap * (rows - 1.0),
                )
            }
        };
    }

    fn put(&mut self, i: usize, centre: Point) {
        self.centres[i] = centre;
        let Kind::Pack(axis) = self.kinds[i] else {
            return;
        };
        let members = self.members[i].clone();
        let (gap, size) = (self.gap(i), self.sizes[i]);
        let corner = centre - size / 2.0;
        let cols = self.columns(i);
        let cell = members.iter().fold(Vec2::ZERO, |m, i| {
            Vec2::new(m.x.max(self.sizes[*i].x), m.y.max(self.sizes[*i].y))
        });
        let mut along = 0.0;
        for (j, m) in members.into_iter().enumerate() {
            let own = self.sizes[m];
            let at = match axis {
                Axis::Row => Point::new(corner.x + along + own.x / 2.0, centre.y),
                Axis::Column => Point::new(centre.x, corner.y + along + own.y / 2.0),
                Axis::Grid => {
                    let (col, row) = ((j % cols) as f64, (j / cols) as f64);
                    corner
                        + Vec2::new(
                            col * (cell.x + gap) + cell.x / 2.0,
                            row * (cell.y + gap) + cell.y / 2.0,
                        )
                }
            };
            along += gap
                + match axis {
                    Axis::Row => own.x,
                    _ => own.y,
                };
            self.put(m, at);
        }
    }

    fn area(&self, i: usize) -> Rect {
        Rect::from_center_size(self.centres[i], self.sizes[i].to_size())
    }
}

fn stagger(
    i: usize,
    parts: &mut [Part],
    kinds: &[Kind],
    members: &[Vec<usize>],
) -> Result<(), Error> {
    let start = parts[i].at.unwrap_or(0.0);
    let every = seconds("every", parts[i].every)?.unwrap_or(EVERY);
    for (j, m) in members[i].iter().enumerate() {
        if parts[*m].at.is_none() && parts[*m].on.is_empty() {
            parts[*m].at = Some(start + every * j as f64);
        }
        if matches!(kinds[*m], Kind::Pack(_)) {
            stagger(*m, parts, kinds, members)?;
        }
    }
    Ok(())
}

fn began(i: usize, parts: &[Part], members: &[Vec<usize>]) -> f64 {
    if members[i].is_empty() {
        return parts[i].at.unwrap_or(0.0);
    }
    members[i]
        .iter()
        .map(|m| began(*m, parts, members))
        .fold(f64::INFINITY, f64::min)
}

pub(super) struct Arranged {
    /// Back to front.
    pub prims: Vec<Prim>,
    /// How many parts it was written as, each repeat's copies counted.
    pub written: usize,
    pub tracks: HashMap<String, BezPath>,
}

pub(super) fn arrange(
    pal: &Pal,
    d: &Drawing,
    k: f64,
    fonts: &mut Fonts,
) -> Result<Arranged, Error> {
    let kit = pal.kit;
    let n = d.parts.len();
    let numbered = |i: usize| {
        move |e: Error| match e {
            Error::Invalid(why) => invalid(format!("part {}: {why}", i + 1)),
            other => other,
        }
    };
    let wrong = |i: usize, why: String| numbered(i)(invalid(why));

    let mut ids: HashMap<&str, usize> = HashMap::new();
    for (i, part) in d.parts.iter().enumerate() {
        if part.id.is_empty() {
            continue;
        }
        let spelt = part.id.len() <= 40
            && part
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !spelt {
            return Err(wrong(
                i,
                "an id is up to 40 letters, digits, - and _".into(),
            ));
        }
        if part.repeat.is_some() {
            return Err(wrong(
                i,
                "a repeated part has no id: its copies couldn't be told apart".into(),
            ));
        }
        if ids.insert(part.id.as_str(), i).is_some() {
            return Err(wrong(i, format!("the id \"{}\" is used twice", part.id)));
        }
    }
    let unknown = |id: &str| format!("no part has the id \"{id}\"");

    let mut kinds = Vec::with_capacity(n);
    for (i, part) in d.parts.iter().enumerate() {
        kinds.push(kind(part).map_err(numbered(i))?);
        if part
            .then
            .iter()
            .any(|s| !s.parts.is_empty() || !s.except.is_empty())
        {
            return Err(wrong(
                i,
                "parts and except go on a step of the drawing's own then".into(),
            ));
        }
    }

    let mut members: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut parent: Vec<Option<usize>> = vec![None; n];
    for (i, part) in d.parts.iter().enumerate() {
        let Some(list) = part
            .row
            .as_ref()
            .or(part.column.as_ref())
            .or(part.grid.as_ref())
        else {
            continue;
        };
        if !matches!(kinds[i], Kind::Pack(_)) {
            continue;
        }
        if list.is_empty() || list.len() > 50 {
            return Err(wrong(
                i,
                "a row, column or grid places 1 to 50 parts, by their ids".into(),
            ));
        }
        if !sane(&[part.gap.unwrap_or(0.0)]) || part.gap.is_some_and(|g| g < 0.0) {
            return Err(wrong(i, "gap is 0 or more".into()));
        }
        if part.xy.is_some_and(|p| !sane(&p)) {
            return Err(wrong(i, "xy is the point its middle sits on".into()));
        }
        for id in list {
            let m = *ids.get(id.as_str()).ok_or_else(|| wrong(i, unknown(id)))?;
            if m == i || kinds[m] == Kind::Link {
                return Err(wrong(
                    i,
                    format!("\"{id}\" can't sit in it: a link follows its ends, and a row can't hold itself"),
                ));
            }
            if parent[m].is_some() {
                return Err(wrong(
                    i,
                    format!("\"{id}\" already sits in another row, column or grid"),
                ));
            }
            parent[m] = Some(i);
            members[i].push(m);
        }
    }
    for i in 0..n {
        let (mut up, mut steps) = (parent[i], 0);
        while let Some(p) = up {
            if p == i || steps > n {
                return Err(wrong(
                    i,
                    "a row, column or grid can't sit inside itself".into(),
                ));
            }
            (up, steps) = (parent[p], steps + 1);
        }
    }

    let mut parts = d.parts.clone();
    if d.then.len() > 16 {
        return Err(invalid("a drawing's own then has at most 16 steps"));
    }
    for (s, step) in d.then.iter().enumerate() {
        let wrong = |why: String| invalid(format!("the drawing's step {}: {why}", s + 1));
        if !step.parts.is_empty() && !step.except.is_empty() {
            return Err(wrong("name its parts or all except some, not both".into()));
        }
        let mut named = vec![false; n];
        for id in step.parts.iter().chain(&step.except) {
            let i = *ids.get(id.as_str()).ok_or_else(|| wrong(unknown(id)))?;
            mark(i, &members, &mut named);
        }
        let all_but = step.parts.is_empty();
        let plain = Step {
            parts: Vec::new(),
            except: Vec::new(),
            ..step.clone()
        };
        for (i, part) in parts.iter_mut().enumerate() {
            if named[i] == all_but || matches!(kinds[i], Kind::Pack(_)) {
                continue;
            }
            // What a kind can't change is left as it is, not refused: "all except" reaches every kind.
            let mut own = plain.clone();
            match kinds[i] {
                Kind::Link => own.fill = String::new(),
                Kind::Icon => (own.stroke, own.draw) = (String::new(), None),
                _ => {}
            }
            if part.text.is_some() || part.image.is_some() {
                (own.stroke, own.draw) = (String::new(), None);
            }
            if part.text.is_some()
                || part.image.as_deref().is_some_and(svg)
                || kinds[i] != Kind::Plain
            {
                own.tilt = None;
            }
            // What has faded out stays gone: dimming the rest mustn't bring a spent dot back.
            let at = own.at.unwrap_or(0.0);
            let before = part
                .then
                .iter()
                .filter(|s| s.opacity.is_some() && s.at.unwrap_or(0.0) <= at)
                .max_by(|a, b| a.at.unwrap_or(0.0).total_cmp(&b.at.unwrap_or(0.0)))
                .map_or(part.opacity, |s| s.opacity);
            if before == Some(0.0) {
                own.opacity = None;
            }
            part.then.extend(steps(&[own], |s, o| {
                (o.fill, o.stroke, o.draw) = (s.fill.clone(), s.stroke.clone(), s.draw);
            }));
        }
    }

    let mut fits: Vec<Option<Fit>> = vec![None; n];
    let mut natural = vec![Point::ZERO; n];
    let mut layout = Layout {
        parts: &d.parts,
        kinds: &kinds,
        members: &members,
        sizes: vec![Vec2::ZERO; n],
        centres: vec![Point::ZERO; n],
    };
    for (i, part) in d.parts.iter().enumerate() {
        match kinds[i] {
            Kind::Node => {
                let fit = node_fit(kit, part, k, fonts).map_err(numbered(i))?;
                layout.sizes[i] = fit.size;
                fits[i] = Some(fit);
            }
            Kind::Icon => {
                let side = part.size.unwrap_or(ICON_SIZE);
                if !(8.0..=2000.0).contains(&side) {
                    return Err(wrong(i, "an icon's size is its side, 8 to 2000".into()));
                }
                layout.sizes[i] = Vec2::new(side, side);
            }
            Kind::Plain if !part.id.is_empty() || !part.next_to.is_empty() => {
                let r = written(kit, part, k, fonts);
                layout.sizes[i] = r.size().to_vec2();
                natural[i] = r.center();
            }
            _ => {}
        }
    }
    for i in 0..n {
        let part = &d.parts[i];
        if parent[i].is_some() && !part.next_to.is_empty() {
            return Err(wrong(
                i,
                "its row, column or grid places it: leave out next_to".into(),
            ));
        }
        if parent[i].is_some() || !part.next_to.is_empty() {
            continue;
        }
        let placed = part.xy.filter(|p| sane(p)).map(|[x, y]| Point::new(x, y));
        let centre = match kinds[i] {
            Kind::Link => continue,
            Kind::Plain => natural[i],
            Kind::Pack(_) => {
                layout.measure(i);
                placed.unwrap_or(Point::new(d.size[0] / 2.0, d.size[1] / 2.0))
            }
            Kind::Node | Kind::Icon => {
                let boxed = part
                    .rect
                    .map(|[x, y, w, h]| Point::new(x + w / 2.0, y + h / 2.0));
                let half = layout.sizes[i].x / 2.0;
                let placed = placed.map(|p| match part.align {
                    Some(Align::Start) => p + Vec2::new(half, 0.0),
                    Some(Align::End) => p - Vec2::new(half, 0.0),
                    _ => p,
                });
                boxed.or(placed).ok_or_else(|| {
                    wrong(
                        i,
                        "it needs a place: xy (the point its middle sits on), or a row, column or grid to sit in".into(),
                    )
                })?
            }
        };
        layout.put(i, centre);
        if matches!(kinds[i], Kind::Pack(_)) {
            stagger(i, &mut parts, &kinds, &members).map_err(numbered(i))?;
        }
    }

    // A part may sit next to one that sits next to another: each is placed
    // once what it sits next to is.
    let mut waiting: Vec<usize> = (0..n).filter(|i| !d.parts[*i].next_to.is_empty()).collect();
    while let Some(&first) = waiting.first() {
        let mut still = Vec::new();
        for &i in &waiting {
            let part = &d.parts[i];
            let to = *ids
                .get(part.next_to.as_str())
                .ok_or_else(|| wrong(i, unknown(&part.next_to)))?;
            if kinds[to] == Kind::Link {
                return Err(wrong(
                    i,
                    "next_to takes a part with a place, not a link".into(),
                ));
            }
            if waiting.contains(&to) {
                still.push(i);
                continue;
            }
            let gap = part.gap.unwrap_or(NEXT_TO);
            if !(0.0..=500.0).contains(&gap) {
                return Err(wrong(i, "gap is 0 to 500".into()));
            }
            let (r, size) = (layout.area(to), layout.sizes[i]);
            let c = r.center();
            let centre = match part.side.unwrap_or(Side::Below) {
                Side::Below => Point::new(c.x, r.y1 + gap + size.y / 2.0),
                Side::Above => Point::new(c.x, r.y0 - gap - size.y / 2.0),
                Side::Left => Point::new(r.x0 - gap - size.x / 2.0, c.y),
                Side::Right => Point::new(r.x1 + gap + size.x / 2.0, c.y),
            };
            layout.put(i, centre);
        }
        if still.len() == waiting.len() {
            return Err(wrong(
                first,
                "parts next_to each other go round in a circle: give one of them xy".into(),
            ));
        }
        waiting = still;
    }

    // Links arriving on one edge of a part spread along it, in the order
    // they come from, so their arrowheads don't pile up.
    let mut arrivals: HashMap<(usize, bool, bool), Vec<(f64, usize)>> = HashMap::new();
    for (i, part) in d.parts.iter().enumerate() {
        let Some([from, to]) = &part.link else {
            continue;
        };
        if let (Kind::Link, Some(a), Some(b)) =
            (kinds[i], ids.get(from.as_str()), ids.get(to.as_str()))
        {
            let (ra, rb) = (layout.area(*a), layout.area(*b));
            let (across, forward) = heading(ra, rb);
            let came = if across { ra.center().y } else { ra.center().x };
            arrivals
                .entry((*b, across, forward))
                .or_default()
                .push((came, i));
        }
    }
    let mut shifts = vec![0.0; n];
    for ((b, across, _), mut links) in arrivals {
        links.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        let edge = if across {
            layout.sizes[b].y
        } else {
            layout.sizes[b].x
        };
        let m = links.len() as f64;
        let apart = SPREAD.min(0.5 * edge / (m - 1.0).max(1.0));
        for (j, (_, i)) in links.into_iter().enumerate() {
            shifts[i] = (j as f64 - (m - 1.0) / 2.0) * apart;
        }
    }

    let mut prims = Vec::new();
    let mut tracks = HashMap::new();
    let mut count = 0;
    for i in 0..n {
        let number = i + 1;
        let part = &parts[i];
        let centre = layout.centres[i];
        // No early exit: the outermost row that turns wins.
        let (mut up, mut plane) = (parent[i], None);
        while let Some(p) = up {
            if d.parts[p].tilt.is_some() {
                plane = Some(p);
            }
            up = parent[p];
        }
        let flat = matches!(kinds[i], Kind::Node | Kind::Icon)
            || part.text.is_some()
            || part.image.as_deref().is_some_and(svg);
        if plane.is_some() && flat {
            return Err(wrong(
                i,
                "it's in a row that turns in depth, which holds only rects, ellipses, paths, PNGs and JPEGs".into(),
            ));
        }
        match kinds[i] {
            Kind::Pack(_) => {}
            Kind::Link => {
                count += 1;
                let [from, to] = part.link.clone().unwrap_or_default();
                let end = |id: &str| ids.get(id).copied().ok_or_else(|| wrong(i, unknown(id)));
                let (a, b) = (end(&from)?, end(&to)?);
                if a == b || kinds[a] == Kind::Link || kinds[b] == Kind::Link {
                    return Err(wrong(
                        i,
                        "a link joins two different parts, neither of them a link".into(),
                    ));
                }
                let clear = part.gap.unwrap_or(CLEAR);
                if !(0.0..=500.0).contains(&clear) {
                    return Err(wrong(i, "a link's gap is 0 to 500".into()));
                }
                let bend = part.bend.unwrap_or(Bend::Curve);
                let path = route(layout.area(a), layout.area(b), bend, clear, shifts[i])
                    .ok_or_else(|| {
                        wrong(
                            i,
                            format!("\"{from}\" and \"{to}\" need room between them for a link"),
                        )
                    })?;
                let mut plain = Part {
                    id: String::new(),
                    link: None,
                    bend: None,
                    gap: None,
                    ..part.clone()
                };
                if plain.stroke.is_empty() {
                    plain.stroke = "muted".into();
                }
                if plain.at.is_none() && plain.on.is_empty() {
                    let (a, b) = (began(a, &parts, &members), began(b, &parts, &members));
                    plain.at = Some((b - LEAD).max(a).max(0.0));
                }
                if !part.id.is_empty() {
                    tracks.insert(part.id.clone(), path.clone());
                }
                prims.push(Prim {
                    part: plain,
                    outline: Some(path),
                    by: Vec2::ZERO,
                    about: None,
                    pivot: None,
                    number,
                });
            }
            Kind::Plain => {
                let put = parent[i].is_some() || !part.next_to.is_empty();
                let moved = if put { centre - natural[i] } else { Vec2::ZERO };
                let line = part.line.as_ref().map(|points| {
                    let mut path = BezPath::new();
                    for (j, [x, y]) in points.iter().enumerate() {
                        if j == 0 {
                            path.move_to((*x, *y));
                        } else {
                            path.line_to((*x, *y));
                        }
                    }
                    path
                });
                let written = part.path.as_ref().and_then(|d| BezPath::from_svg(d).ok());
                if let (false, Some(path)) = (part.id.is_empty(), line.or(written)) {
                    tracks.insert(part.id.clone(), Affine::translate(moved) * path);
                }
                for (mut copy, by) in copies(part).map_err(numbered(i))? {
                    count += 1;
                    if put && copy.text.is_some() && copy.xy.is_none() {
                        copy.xy = Some([0.0, 0.0]);
                    }
                    (copy.next_to, copy.side, copy.gap) = (String::new(), None, None);
                    let pivot = match plane {
                        Some(p) if copy.tilt.is_none() => {
                            copy.tilt = d.parts[p].tilt;
                            Some(layout.area(p).center())
                        }
                        _ => None,
                    };
                    prims.push(Prim {
                        part: copy,
                        outline: None,
                        by: by + moved,
                        about: None,
                        pivot,
                        number,
                    });
                }
            }
            Kind::Icon => {
                for (copy, by) in copies(part).map_err(numbered(i))? {
                    count += 1;
                    let base = Part {
                        at: copy.at,
                        on: copy.on.clone(),
                        opacity: copy.opacity,
                        clip: copy.clip.clone(),
                        glow: copy.glow.clone(),
                        enter: copy.enter,
                        ..Part::default()
                    };
                    if copy
                        .then
                        .iter()
                        .any(|s| !s.stroke.is_empty() || s.draw.is_some())
                    {
                        return Err(wrong(
                            i,
                            "an icon's steps change its fill, opacity, place and size".into(),
                        ));
                    }
                    let ink = if copy.fill.is_empty() {
                        "ink"
                    } else {
                        &copy.fill
                    };
                    let name = copy.icon.as_deref().unwrap_or("");
                    let made = icon_parts(
                        name,
                        centre,
                        layout.sizes[i].x,
                        ink,
                        &base,
                        &copy.then,
                        |s| s.fill.as_str(),
                    )
                    .map_err(numbered(i))?;
                    for (j, (part, outline)) in made.into_iter().enumerate() {
                        prims.push(Prim {
                            // One glow, under the outline.
                            part: Part {
                                glow: part.glow.filter(|_| j == 1),
                                ..part
                            },
                            outline,
                            by,
                            about: Some(centre),
                            pivot: None,
                            number,
                        });
                    }
                }
            }
            Kind::Node => {
                for (copy, by) in copies(part).map_err(numbered(i))? {
                    count += 1;
                    // A copy's words differ ("{#}"), so its size is its own.
                    let (fit, size) = match (fits[i], part.repeat.is_some()) {
                        (Some(fit), false) => (fit, layout.sizes[i]),
                        _ => {
                            let fit = node_fit(kit, &copy, k, fonts).map_err(numbered(i))?;
                            (fit, fit.size)
                        }
                    };
                    let made = node_parts(pal, &copy, centre, &fit, size).map_err(numbered(i))?;
                    prims.extend(made.into_iter().map(|(part, outline)| Prim {
                        part,
                        outline,
                        by,
                        about: Some(centre),
                        pivot: None,
                        number,
                    }));
                }
            }
        }
    }
    Ok(Arranged {
        prims,
        written: count,
        tracks,
    })
}

#[cfg(test)]
mod tests {
    use crate::{Drawing, Frame, Graphic, Look, Place, Renderer, Scene};

    fn graphic(json: &str) -> Graphic {
        let drawing: Drawing = serde_json::from_str(json).unwrap();
        Graphic {
            scene: Scene::Drawing(drawing),
            look: Look::built_in("clean").unwrap(),
            width: 960,
            height: 540,
            fps: 30,
            seconds: 6.0,
            place: Place::Usual,
            cut: None,
        }
    }

    fn frame(json: &str, t: f64) -> Frame {
        Renderer::new().frame(&graphic(json), t, 1.0).unwrap()
    }

    fn refusal(json: &str) -> String {
        match Renderer::new().frame(&graphic(json), 1.0, 1.0) {
            Err(e) => e.to_string(),
            Ok(_) => "drawn".into(),
        }
    }

    /// The pixel at a point of the 1920 by 1080 canvas.
    fn at(f: &Frame, x: f64, y: f64) -> [u8; 4] {
        let i = ((y / 2.0) as usize * f.width as usize + (x / 2.0) as usize) * 4;
        [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    #[test]
    fn a_node_is_a_shape_that_fits_its_words_with_its_middle_on_its_point() {
        let node = |words: &str, more: &str| {
            format!(
                r##"{{"parts":[{{"node":"{words}","xy":[960,540],"fill":"#FF0000","enter":"cut"{more}}}]}}"##
            )
        };
        let short = frame(&node("Hi", ""), 1.0);
        let long = frame(&node("A much longer label", ""), 1.0);
        for f in [&short, &long] {
            assert_eq!(at(f, 960.0, 505.0), RED, "above the words, inside the box");
            assert_eq!(at(f, 960.0, 420.0)[3], 0, "clear above it");
        }
        assert_eq!(
            at(&short, 760.0, 540.0)[3],
            0,
            "a short label's box ends sooner"
        );
        assert_eq!(at(&long, 760.0, 540.0), RED);
        let fixed = frame(&node("Hi", r#","rect":[100,100,800,400]"#), 1.0);
        assert_eq!(at(&fixed, 150.0, 150.0), RED, "a rect fixes its box");
        for shape in ["box", "pill", "circle", "window", "cylinder", "none"] {
            let more = format!(r#","shape":"{shape}","icon":"database","note":"12 ms""#);
            let f = frame(&node("Orders", &more), 1.0);
            assert!(f.rgba.chunks(4).any(|p| p[3] > 0), "{shape}");
        }
    }

    #[test]
    fn rows_columns_and_grids_place_their_members_and_bring_them_in_one_by_one() {
        let boxes = r##"{"id":"a","rect":[0,0,100,100],"fill":"#FF0000","enter":"cut"},
            {"id":"b","rect":[0,0,100,100],"fill":"#0000FF","enter":"cut"}"##;
        let row = format!(
            r#"{{"parts":[{boxes},{{"row":["a","b"],"xy":[960,540],"gap":100,"at":1,"every":1}}]}}"#
        );
        let both = frame(&row, 2.5);
        assert_eq!(at(&both, 860.0, 540.0), RED);
        assert_eq!(at(&both, 1060.0, 540.0), BLUE);
        assert_eq!(at(&both, 960.0, 540.0)[3], 0, "the gap between them");
        let first = frame(&row, 1.5);
        assert_eq!(at(&first, 860.0, 540.0), RED);
        assert_eq!(
            at(&first, 1060.0, 540.0)[3],
            0,
            "the second comes a second later"
        );

        let column =
            format!(r#"{{"parts":[{boxes},{{"column":["a","b"],"xy":[400,400],"gap":40}}]}}"#);
        let f = frame(&column, 2.0);
        assert_eq!(at(&f, 400.0, 330.0), RED);
        assert_eq!(at(&f, 400.0, 470.0), BLUE);

        let grid = format!(
            r##"{{"parts":[{boxes},{{"id":"c","rect":[0,0,100,100],"fill":"#00FF00","enter":"cut"}},
            {{"grid":["a","b","c"],"xy":[960,540],"gap":20}}]}}"##
        );
        let f = frame(&grid, 2.0);
        assert_eq!(at(&f, 900.0, 480.0), RED);
        assert_eq!(at(&f, 1020.0, 480.0), BLUE);
        assert_eq!(
            at(&f, 900.0, 600.0),
            [0, 255, 0, 255],
            "the third starts a new line"
        );

        let nested = format!(
            r#"{{"parts":[{boxes},{{"id":"pair","column":["a","b"],"gap":0}},
            {{"id":"n","node":"Next","fill":"ink","enter":"cut"}},
            {{"row":["pair","n"],"xy":[960,540],"gap":50}}]}}"#
        );
        let f = frame(&nested, 2.0);
        assert_eq!(
            at(&f, 830.0, 490.0)[..3],
            RED[..3],
            "a column sits in a row"
        );
    }

    #[test]
    fn nodes_of_one_shape_in_a_column_take_the_widest_ones_size() {
        let json = r##"{"parts":[
            {"id":"a","node":"Hi","fill":"#FF0000","enter":"cut"},
            {"id":"b","node":"A much longer label","fill":"#0000FF","enter":"cut"},
            {"column":["a","b"],"xy":[960,540],"at":0,"every":0}]}"##;
        let f = frame(json, 1.0);
        assert_eq!(at(&f, 780.0, 505.0), RED, "as wide as the one under it");
        assert_eq!(at(&f, 780.0, 650.0), BLUE);
    }

    #[test]
    fn a_link_runs_from_the_edge_of_one_part_to_the_edge_of_the_other() {
        let joined = |b_top: f64, more: &str| {
            format!(
                r##"{{"parts":[{{"id":"a","rect":[100,500,100,100],"fill":"#FF0000","enter":"cut"}},
                {{"id":"b","rect":[700,{b_top},100,100],"fill":"#FF0000","enter":"cut","at":2}},
                {{"link":["a","b"],"stroke":"#0000FF","width":10,"gap":20{more}}}]}}"##
            )
        };
        let level = frame(&joined(500.0, r#","at":0,"enter":"cut""#), 1.0);
        assert_eq!(at(&level, 450.0, 550.0), BLUE);
        assert_eq!(
            at(&level, 208.0, 550.0)[3],
            0,
            "it keeps its gap from the part"
        );
        assert_eq!(at(&level, 692.0, 550.0)[3], 0);

        for bend in ["curve", "elbow", "straight"] {
            let more = format!(r#","at":0,"enter":"cut","bend":"{bend}""#);
            let f = frame(&joined(800.0, &more), 1.0);
            assert_eq!(at(&f, 450.0, 700.0), BLUE, "{bend}: through the middle");
            let square = at(&f, 240.0, 550.0) == BLUE;
            assert_eq!(
                square,
                bend != "straight",
                "{bend}: leaves square to the edge"
            );
        }

        let timed = joined(500.0, "");
        assert_eq!(at(&frame(&timed, 1.5), 300.0, 550.0)[3], 0, "not yet");
        assert_eq!(
            at(&frame(&timed, 2.6), 300.0, 550.0),
            BLUE,
            "just ahead of its end"
        );
    }

    #[test]
    fn links_arriving_on_one_edge_spread_along_it() {
        let json = r##"{"parts":[
            {"id":"a","rect":[100,200,100,100],"fill":"#FF0000","enter":"cut"},
            {"id":"b","rect":[100,800,100,100],"fill":"#FF0000","enter":"cut"},
            {"id":"to","rect":[900,400,200,300],"fill":"#FF0000","enter":"cut"},
            {"link":["a","to"],"stroke":"#0000FF","width":6,"gap":0,"enter":"cut","at":0},
            {"link":["b","to"],"stroke":"#0000FF","width":6,"gap":0,"enter":"cut","at":0}]}"##;
        let f = frame(json, 1.0);
        assert_eq!(at(&f, 892.0, 535.0), BLUE, "the upper one arrives higher");
        assert_eq!(at(&f, 892.0, 565.0), BLUE);
        assert_eq!(at(&f, 892.0, 550.0)[3], 0, "neither at the very middle");
    }

    #[test]
    fn a_drawings_own_step_changes_the_parts_it_names_or_all_but_them() {
        let with = |then: &str| {
            format!(
                r##"{{"parts":[{{"id":"a","rect":[100,100,200,200],"fill":"#FF0000","enter":"cut"}},
                {{"id":"b","rect":[500,100,200,200],"fill":"#FF0000","enter":"cut"}},
                {{"id":"c","rect":[900,100,200,200],"fill":"#FF0000","enter":"cut"}},
                {{"id":"pair","row":["b","c"],"xy":[800,200],"gap":200,"every":0}}],
                "then":[{then}]}}"##
            )
        };
        let seen = |f: &Frame| [200.0, 600.0, 1000.0].map(|x| at(f, x, 200.0));
        let spot = frame(
            &with(r#"{"at":1,"over":0.1,"except":["a"],"opacity":0}"#),
            2.0,
        );
        assert_eq!(seen(&spot).map(|p| p[3]), [255, 0, 0]);
        let named = frame(
            &with(r##"{"at":1,"over":0.1,"parts":["pair"],"fill":"#0000FF"}"##),
            2.0,
        );
        assert_eq!(seen(&named), [RED, BLUE, BLUE], "a row's id is its members");
        let all = frame(&with(r##"{"at":1,"over":0.1,"fill":"#0000FF"}"##), 2.0);
        assert_eq!(seen(&all), [BLUE, BLUE, BLUE]);
    }

    #[test]
    fn one_step_travels_several_links_across_what_lies_between_them() {
        let json = r##"{"parts":[
            {"id":"a","rect":[100,500,100,100],"fill":"#FF0000","enter":"cut"},
            {"id":"b","rect":[800,500,100,100],"fill":"#FF0000","enter":"cut"},
            {"id":"c","rect":[1500,500,100,100],"fill":"#FF0000","enter":"cut"},
            {"id":"one","link":["a","b"],"stroke":"#FF0000/0","gap":0,"at":0,"enter":"cut"},
            {"id":"two","link":["b","c"],"stroke":"#FF0000/0","gap":0,"at":0,"enter":"cut"},
            {"ellipse":[0,0,40,40],"fill":"#0000FF","enter":"cut","at":1,
             "then":[{"at":1,"over":2,"along":["one","two"]}]}]}"##;
        let dot = |t: f64| {
            let f = frame(json, t);
            let bluish = |p: [u8; 4]| p[2] > 200 && p[0] < 60 && p[3] > 60;
            let found = (0..f.width as usize).find(|x| bluish(at(&f, *x as f64 * 2.0, 550.0)));
            found.map(|x| x * 2)
        };
        let (half, end) = (dot(2.0), dot(3.5));
        assert!(
            half.is_some_and(|x| (790..=870).contains(&x)),
            "half-way it's crossing the middle box: {half:?}"
        );
        assert!(end.is_some_and(|x| x > 1470), "{end:?}");
        let d: Drawing = serde_json::from_str(json).unwrap();
        let back = serde_json::to_value(&d).unwrap();
        assert_eq!(
            back["parts"][5]["then"][0]["along"],
            serde_json::json!(["one", "two"])
        );
        let one: Drawing = serde_json::from_str(
            r#"{"parts":[{"rect":[0,0,9,9],"fill":"ink","then":[{"along":"wire"}]}]}"#,
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(&one).unwrap()["parts"][0]["then"][0]["along"],
            "wire",
            "one id is written back as it was given"
        );
    }

    #[test]
    fn dimming_the_rest_leaves_a_part_that_faded_out_gone() {
        let json = r##"{"parts":[
            {"id":"a","rect":[100,100,200,200],"fill":"#FF0000","enter":"cut"},
            {"rect":[500,100,200,200],"fill":"#FF0000","enter":"cut",
             "then":[{"at":1,"over":0.1,"opacity":0}]},
            {"rect":[900,100,200,200],"fill":"#FF0000","enter":"cut"}],
            "then":[{"at":2,"over":0.1,"except":["a"],"opacity":0.5}]}"##;
        let f = frame(json, 3.0);
        assert_eq!(at(&f, 600.0, 200.0)[3], 0, "spent, it stays gone");
        let dimmed = at(&f, 1000.0, 200.0)[3];
        assert!((120..=135).contains(&dimmed), "{dimmed}");
        assert_eq!(at(&f, 200.0, 200.0), RED);
    }

    #[test]
    fn a_part_sits_next_to_another_wherever_that_one_was_put() {
        let with = |more: &str| {
            format!(
                r##"{{"parts":[
                {{"id":"a","rect":[0,0,200,100],"fill":"#FF0000","enter":"cut"}},
                {{"id":"b","rect":[0,0,200,100],"fill":"#FF0000","enter":"cut"}},
                {{"row":["a","b"],"xy":[960,540],"gap":200,"every":0}},
                {more}]}}"##
            )
        };
        let label = |more: &str| {
            format!(r##"{{"rect":[0,0,100,40],"fill":"#0000FF","enter":"cut"{more}}}"##)
        };
        // The row puts b at 1060 to 1260 across, 490 to 590 down.
        let below = frame(&with(&label(r#","next_to":"b""#)), 1.0);
        assert_eq!(at(&below, 1160.0, 626.0), BLUE);
        assert_eq!(at(&below, 1160.0, 598.0)[3], 0, "a gap between them");
        let right = frame(
            &with(&label(r#","next_to":"b","side":"right","gap":50"#)),
            1.0,
        );
        assert_eq!(at(&right, 1360.0, 540.0), BLUE);
        assert_eq!(at(&right, 1285.0, 540.0)[3], 0);
        let chain = format!(
            "{},{}",
            label(r#","id":"l","next_to":"b""#),
            label(r#","next_to":"l""#)
        );
        assert_eq!(at(&frame(&with(&chain), 1.0), 1160.0, 682.0), BLUE);
        for (more, why) in [
            (label(r#","next_to":"nope""#), "no part has the id"),
            (label(r#","next_to":"b","xy":[5,5]"#), "leave out xy"),
            (label(r#","side":"left""#), "side goes with next_to"),
            (
                format!(
                    "{},{}",
                    label(r#","id":"x","next_to":"y""#),
                    label(r#","id":"y","next_to":"x""#)
                ),
                "round in a circle",
            ),
        ] {
            let e = refusal(&with(&more));
            assert!(e.contains(why), "{e}");
        }
        let member = r##"{"parts":[{"id":"a","rect":[0,0,9,9],"fill":"ink"},
            {"id":"b","rect":[0,0,9,9],"fill":"ink","next_to":"a"},{"row":["b"]}]}"##;
        assert!(refusal(member).contains("leave out next_to"));
    }

    #[test]
    fn a_part_travels_along_a_link_from_its_start_to_its_end() {
        let json = r##"{"parts":[
            {"id":"a","rect":[100,500,100,100],"fill":"#FF0000","enter":"cut"},
            {"id":"b","rect":[1500,500,100,100],"fill":"#FF0000","enter":"cut"},
            {"id":"wire","link":["a","b"],"stroke":"#FF0000/0","gap":0,"at":0,"enter":"cut"},
            {"ellipse":[0,0,40,40],"fill":"#0000FF","enter":"cut","at":1,
             "then":[{"at":1,"over":2,"along":"wire"}]}]}"##;
        let dot = |t: f64| {
            let f = frame(json, t);
            // Moving, it's blurred along its way: bluish is enough.
            let bluish = |p: [u8; 4]| p[2] > 200 && p[0] < 60 && p[3] > 60;
            let found = (0..f.width as usize).find(|x| bluish(at(&f, *x as f64 * 2.0, 550.0)));
            found.map(|x| x * 2)
        };
        assert_eq!(
            at(&frame(json, 1.0), 20.0, 20.0)[3],
            0,
            "never where it was written"
        );
        let (start, later, end) = (dot(1.02), dot(1.5), dot(3.5));
        assert!(start.is_some_and(|x| x < 230), "{start:?}");
        assert!(later > start && end > later, "{start:?} {later:?} {end:?}");
        assert!(end.is_some_and(|x| x > 1470), "{end:?}");
        let e = refusal(r#"{"parts":[{"rect":[0,0,9,9],"fill":"ink","then":[{"along":"x"}]}]}"#);
        assert!(e.contains("\"x\" isn't one"), "{e}");
    }

    #[test]
    fn an_icon_is_drawn_by_name_in_its_fill() {
        let json = r##"{"parts":[{"icon":"database","xy":[960,540],"size":400,"fill":"#FF0000","enter":"cut"}]}"##;
        let f = frame(json, 1.0);
        let solid = f.rgba.chunks(4).filter(|p| p[..] == RED).count();
        assert!(solid > 2000, "{solid} pixels of its outline");
        assert_eq!(at(&f, 700.0, 540.0)[3], 0, "nothing past its square");
        let e = refusal(r#"{"parts":[{"icon":"person","xy":[0,0]}]}"#);
        assert!(e.contains("part 1") && e.contains("no icon called"), "{e}");
    }

    #[test]
    fn what_cant_be_arranged_is_refused_with_the_reason() {
        let node = r#"{"id":"a","node":"A","xy":[500,500]}"#;
        let cases = [
            (
                r#"{"link":["a","nobody"]}"#.to_string(),
                "no part has the id \"nobody\"",
            ),
            (node.to_string(), "used twice"),
            (r#"{"node":"B"}"#.into(), "it needs a place"),
            (r#"{"id":"r","row":["r"]}"#.into(), "can't hold itself"),
            (
                r#"{"row":["a"]},{"column":["a"]}"#.into(),
                "already sits in another",
            ),
            (
                r#"{"rect":[0,0,9,9],"fill":"ink","note":"x"}"#.into(),
                "go on a node",
            ),
            (
                r#"{"rect":[0,0,9,9],"fill":"ink","then":[{"parts":["a"],"opacity":0}]}"#.into(),
                "the drawing's own then",
            ),
            (
                r#"{"id":"b","node":"B","xy":[900,500]},{"link":["a","b"],"fill":"ink"}"#.into(),
                "no fill",
            ),
            (
                r#"{"id":"c","node":"C","xy":[0,0],"repeat":{"times":2,"by":[9,9]}}"#.into(),
                "has no id",
            ),
            (
                r#"{"node":"B","xy":[0,0],"text":"B"}"#.into(),
                "give exactly one of",
            ),
            (
                r#"{"id":"b","node":"B","xy":[510,500]},{"link":["a","b"]}"#.into(),
                "need room between them",
            ),
        ];
        for (more, why) in cases {
            let e = refusal(&format!(r#"{{"parts":[{node},{more}]}}"#));
            assert!(e.contains(why), "{more}: {e}");
        }
        let e = refusal(&format!(
            r#"{{"parts":[{node}],"then":[{{"parts":["a"],"except":["a"],"opacity":0}}]}}"#
        ));
        assert!(
            e.contains("the drawing's step 1") && e.contains("not both"),
            "{e}"
        );
    }
}
