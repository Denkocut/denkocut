//! Illustrations of the things a speaker talks about, built from flat cards
//! in the look's colours: objects and screens, never people. Each is drawn
//! on a 1000 by 700 canvas and fitted to its area; its parts come in one
//! after another.

use std::sync::Arc;

use vello_cpu::kurbo::{Affine, BezPath, Circle, Point, Rect, Shape, Vec2};

use super::icon::{icon, Icon};
use super::Kit;
use crate::draw::Item;
use crate::look::Color;
use crate::Error;

pub const ARTS: [&str; 5] = ["video", "reviews", "growth", "chat", "browser"];

const W: f64 = 1000.0;
const H: f64 = 700.0;
/// Seconds between one part and the next, at pace 1.
const STEP: f64 = 0.11;

pub fn art_names() -> impl Iterator<Item = &'static str> {
    ARTS.iter().copied()
}

/// The colours an illustration is drawn in, worked out from its look.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Paint {
    pub backdrop: Color,
    pub card: Color,
    /// Shapes standing for text on a card.
    pub line: Color,
    pub strong: Color,
    pub accent: Color,
    /// The accent, darkened: screens and buttons.
    pub deep: Color,
    pub on_accent: Color,
    pub shadow: Color,
}

impl Paint {
    pub fn new(ink: Color, accent: Color, surface: Color) -> Paint {
        let (ink, accent, surface) = (ink.opaque(), accent.opaque(), surface.opaque());
        let dark = surface.luminance() < 0.4;
        let (backdrop, card, on_card) = if dark {
            (
                surface,
                ink.mix(Color::rgba(255, 255, 255, 255), 0.4),
                surface,
            )
        } else {
            (surface.mix(ink, 0.06), surface, ink)
        };
        Paint {
            backdrop,
            card,
            line: card.mix(on_card, 0.16),
            strong: card.mix(on_card, 0.62),
            accent,
            deep: accent.mix(on_card, 0.62),
            on_accent: if accent.luminance() > 0.45 {
                Color::rgba(17, 17, 17, 255)
            } else {
                Color::rgba(255, 255, 255, 255)
            },
            shadow: Color::rgba(0, 0, 0, if dark { 110 } else { 40 }),
        }
    }
}

pub(crate) struct Art {
    name: &'static str,
    icon: Option<Icon>,
    paint: Paint,
}

impl Art {
    pub fn new(name: &str, paint: Paint) -> Result<Art, Error> {
        let name = ARTS
            .iter()
            .copied()
            .find(|a| *a == name.trim())
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "there's no illustration called \"{}\": it's one of {}",
                    name.trim(),
                    ARTS.join(", ")
                ))
            })?;
        let badge = match name {
            "video" | "chat" => Some("heart"),
            "growth" => Some("growth"),
            _ => None,
        };
        Ok(Art {
            name,
            icon: badge.map(icon).transpose()?,
            paint,
        })
    }

    /// Fitted into `area`, against its left edge (`align` 0), its right (1)
    /// or between; its first part starts to come in at `start`.
    pub fn draw(
        &self,
        kit: &Kit,
        area: Rect,
        align: f64,
        t: f64,
        start: f64,
        items: &mut Vec<Item>,
    ) {
        // Fitted by the canvas's middle: each drawing's widest parts (a badge
        // or a reaction) may reach into the rest.
        let (inset_x, inset_y) = (70.0, 28.0);
        let (fw, fh) = (W - 2.0 * inset_x, H - 2.0 * inset_y);
        let s = (area.width() / fw).min(area.height() / fh);
        let origin = Point::new(
            area.x0 + (area.width() - fw * s) * align - inset_x * s,
            area.y0 + (area.height() - fh * s) / 2.0 - inset_y * s,
        );
        items.push(Item::Group {
            transform: Affine::translate(origin.to_vec2()) * Affine::scale(s),
            opacity: 1.0,
        });
        let mut pen = Pen {
            items,
            kit,
            t,
            start,
            paint: self.paint,
        };
        match self.name {
            "video" => video(&mut pen, self.icon.as_ref()),
            "reviews" => reviews(&mut pen),
            "growth" => growth(&mut pen, self.icon.as_ref()),
            "chat" => chat(&mut pen, self.icon.as_ref()),
            _ => browser(&mut pen),
        }
        pen.items.push(Item::Pop);
    }
}

struct Pen<'a> {
    items: &'a mut Vec<Item>,
    kit: &'a Kit,
    t: f64,
    start: f64,
    paint: Paint,
}

fn r(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
    Rect::new(x0, y0, x1, y1)
}

impl Pen<'_> {
    /// How far part `n` has come in: parts follow one another.
    fn at(&self, n: f64) -> f64 {
        self.kit
            .arrive(self.t, self.start + self.kit.k(STEP) * n, 0.55)
    }

    /// Opens part `n` as it rises and settles about `pivot`, turned by
    /// `turn` degrees; `false` (and nothing to close) before it starts.
    fn open(&mut self, n: f64, pivot: (f64, f64), turn: f64) -> bool {
        let p = self.at(n);
        if p <= 0.0 {
            return false;
        }
        let pivot = Point::new(pivot.0, pivot.1);
        self.items.push(Item::Group {
            transform: Affine::translate((0.0, (1.0 - p) * 46.0))
                * Affine::rotate_about(turn.to_radians(), pivot)
                * Affine::scale_about(0.9 + 0.1 * p, pivot),
            opacity: p.min(1.0),
        });
        true
    }

    fn close(&mut self) {
        self.items.push(Item::Pop);
    }

    fn card(&mut self, rect: Rect, radius: f64, color: Color) {
        self.items.push(Item::Shadow {
            rect: rect + Vec2::new(0.0, 22.0),
            radius,
            blur: 34.0,
            color: self.paint.shadow,
        });
        self.rect(rect, radius, color);
    }

    fn rect(&mut self, rect: Rect, radius: f64, color: Color) {
        self.items.push(Item::Plate {
            rect,
            radius: radius.min(rect.height() / 2.0).min(rect.width() / 2.0),
            color,
        });
    }

    /// A line standing for text.
    fn line(&mut self, x0: f64, y: f64, x1: f64, color: Color) {
        self.rect(r(x0, y - 7.0, x1, y + 7.0), 7.0, color);
    }

    fn shape(&mut self, path: BezPath, color: Color) {
        self.items.push(Item::Shape {
            path: Arc::new(path),
            transform: Affine::IDENTITY,
            color,
        });
    }

    fn circle(&mut self, (x, y): (f64, f64), radius: f64, color: Color) {
        self.shape(Circle::new((x, y), radius).to_path(0.1), color);
    }

    /// Grows from nothing as `p` goes from 0 to 1.
    fn star(&mut self, (x, y): (f64, f64), radius: f64, p: f64, color: Color) {
        if p <= 0.0 {
            return;
        }
        let radius = radius * p.min(1.2);
        let mut path = BezPath::new();
        for i in 0..10 {
            let a = std::f64::consts::PI * (i as f64 / 5.0 - 0.5);
            let k = if i % 2 == 0 { radius } else { radius * 0.45 };
            let pt = Point::new(x + k * a.cos(), y + k * a.sin());
            if i == 0 {
                path.move_to(pt);
            } else {
                path.line_to(pt);
            }
        }
        path.close_path();
        self.shape(path, color.fade(p.min(1.0)));
    }

    fn icon(&mut self, icon: &Icon, (x, y): (f64, f64), size: f64, color: Color) {
        self.items.push(Item::Shape {
            path: icon.outline.clone(),
            transform: Affine::translate((x - size / 2.0, y - size / 2.0))
                * Affine::scale(size / 256.0),
            color,
        });
    }

    fn play(&mut self, (x, y): (f64, f64), radius: f64, color: Color) {
        let mut path = BezPath::new();
        path.move_to((x - radius * 0.4, y - radius * 0.55));
        path.line_to((x + radius * 0.6, y));
        path.line_to((x - radius * 0.4, y + radius * 0.55));
        path.close_path();
        self.shape(path, color);
    }

    /// Seconds since part `n` started, for things that keep moving.
    fn since(&self, n: f64) -> f64 {
        (self.t - self.start - self.kit.k(STEP) * n).max(0.0)
    }
}

fn video(pen: &mut Pen, heart: Option<&Icon>) {
    let c = pen.paint;
    if pen.open(0.0, (500.0, 340.0), 0.0) {
        let screen = r(150.0, 100.0, 850.0, 466.0);
        pen.card(r(120.0, 70.0, 880.0, 612.0), 34.0, c.card);
        pen.rect(screen, 22.0, c.deep);
        pen.items.push(Item::Clip(screen));
        pen.circle((250.0, 140.0), 190.0, c.accent.fade(0.35));
        pen.circle((800.0, 470.0), 230.0, c.accent.fade(0.22));
        pen.close();
        let p = pen.at(2.0);
        if p > 0.0 {
            // A ring that keeps leaving the button, once a second.
            let beat = (pen.since(2.0) * 0.9).fract();
            pen.circle(
                (500.0, 283.0),
                66.0 + 46.0 * beat,
                c.card.fade(0.28 * (1.0 - beat)),
            );
            pen.circle((500.0, 283.0), 66.0 * p.min(1.1), c.card);
            pen.play((500.0, 283.0), 46.0 * p.min(1.1), c.accent);
        }
        pen.rect(r(190.0, 422.0, 810.0, 434.0), 6.0, c.card.fade(0.3));
        let played = 620.0 * 0.42 * pen.at(3.0).clamp(0.0, 1.0);
        if played > 1.0 {
            pen.rect(r(190.0, 422.0, 190.0 + played, 434.0), 6.0, c.card);
            pen.circle((190.0 + played, 428.0), 13.0, c.card);
        }
        for i in 0..5 {
            let p = pen.at(3.5 + 0.6 * i as f64);
            pen.star((196.0 + 56.0 * i as f64, 540.0), 22.0, p, c.accent);
        }
        pen.line(500.0, 526.0, 840.0, c.strong);
        pen.line(500.0, 562.0, 740.0, c.line);
        pen.close();
    }
    if pen.open(5.0, (830.0, 66.0), -4.0) {
        pen.card(r(690.0, 8.0, 966.0, 124.0), 30.0, c.card);
        pen.circle((752.0, 66.0), 36.0, c.accent);
        if let Some(heart) = heart {
            pen.icon(heart, (752.0, 67.0), 42.0, c.on_accent);
        }
        pen.line(808.0, 48.0, 936.0, c.strong);
        pen.line(808.0, 82.0, 892.0, c.line);
        pen.close();
    }
    if pen.open(6.0, (180.0, 600.0), 3.0) {
        pen.card(r(36.0, 548.0, 336.0, 652.0), 52.0, c.card);
        pen.circle((96.0, 600.0), 32.0, c.accent.fade(0.4));
        pen.line(146.0, 582.0, 300.0, c.strong);
        pen.line(146.0, 616.0, 250.0, c.line);
        pen.close();
    }
}

fn reviews(pen: &mut Pen) {
    let c = pen.paint;
    let cards = [
        (r(60.0, 30.0, 640.0, 220.0), -3.0, 0.0, c.accent.fade(0.4)),
        (r(380.0, 250.0, 960.0, 440.0), 2.5, 2.0, c.deep),
        (r(110.0, 476.0, 690.0, 666.0), -1.5, 4.0, c.accent),
    ];
    for (card, turn, n, avatar) in cards {
        let centre = card.center();
        if !pen.open(n, (centre.x, centre.y), turn) {
            continue;
        }
        let (x, y) = (card.x0, card.y0);
        pen.card(card, 30.0, c.card);
        pen.circle((x + 86.0, y + 95.0), 46.0, avatar);
        pen.line(x + 160.0, y + 52.0, x + 340.0, c.strong);
        for i in 0..5 {
            let p = pen.at(n + 0.8 + 0.35 * i as f64);
            pen.star((x + 176.0 + 46.0 * i as f64, y + 96.0), 18.0, p, c.accent);
        }
        pen.line(x + 160.0, y + 140.0, x + 530.0, c.line);
        pen.line(x + 160.0, y + 168.0, x + 440.0, c.line);
        pen.close();
    }
}

fn growth(pen: &mut Pen, badge: Option<&Icon>) {
    let c = pen.paint;
    let heights = [0.22, 0.34, 0.3, 0.48, 0.64, 0.94];
    let (base, tall, width, gap, left) = (566.0, 330.0, 78.0, 36.0, 176.0);
    if pen.open(0.0, (500.0, 350.0), 0.0) {
        pen.card(r(90.0, 70.0, 910.0, 630.0), 34.0, c.card);
        pen.circle((156.0, 132.0), 14.0, c.accent);
        pen.line(188.0, 132.0, 390.0, c.strong);
        pen.rect(r(700.0, 110.0, 850.0, 154.0), 22.0, c.line);
        for y in [236.0, 346.0, 456.0] {
            pen.rect(r(150.0, y - 1.5, 850.0, y + 1.5), 1.5, c.line);
        }
        let mut tops = Vec::new();
        for (i, h) in heights.iter().enumerate() {
            let p = pen.at(1.5 + 0.5 * i as f64).max(0.0);
            let x = left + (width + gap) * i as f64;
            let top = base - tall * h * p.min(1.05);
            tops.push(Point::new(x + width / 2.0, base - tall * h));
            if p > 0.0 {
                let fill = if i + 1 == heights.len() {
                    c.accent
                } else {
                    c.line.mix(c.strong, 0.25)
                };
                pen.rect(r(x, top, x + width, base), 14.0, fill);
            }
        }
        let first = tops[0] - Vec2::new(0.0, 46.0);
        let last = tops[tops.len() - 1] - Vec2::new(0.0, 52.0);
        let p = pen.at(5.0);
        pen.kit.arrow(pen.items, first, last, p, c.deep);
        pen.close();
    }
    if pen.open(6.0, (860.0, 40.0), 4.0) {
        pen.card(r(730.0, 0.0, 990.0, 96.0), 48.0, c.accent);
        if let Some(badge) = badge {
            pen.icon(badge, (790.0, 48.0), 52.0, c.on_accent);
        }
        pen.line(838.0, 48.0, 950.0, c.on_accent.fade(0.8));
        pen.close();
    }
}

fn chat(pen: &mut Pen, heart: Option<&Icon>) {
    let c = pen.paint;
    if pen.open(0.0, (380.0, 130.0), 0.0) {
        pen.circle((84.0, 170.0), 40.0, c.accent.fade(0.45));
        pen.card(r(150.0, 60.0, 650.0, 196.0), 44.0, c.card);
        pen.line(200.0, 106.0, 590.0, c.strong);
        pen.line(200.0, 150.0, 480.0, c.line);
        pen.close();
    }
    if pen.open(2.0, (640.0, 310.0), 0.0) {
        pen.circle((946.0, 360.0), 40.0, c.deep);
        pen.card(r(360.0, 236.0, 880.0, 396.0), 44.0, c.accent);
        pen.line(410.0, 286.0, 830.0, c.on_accent.fade(0.85));
        pen.line(410.0, 330.0, 760.0, c.on_accent.fade(0.6));
        pen.close();
    }
    if pen.open(3.2, (860.0, 236.0), -6.0) {
        pen.card(r(816.0, 196.0, 900.0, 280.0), 42.0, c.card);
        if let Some(heart) = heart {
            pen.icon(heart, (858.0, 238.0), 44.0, c.accent);
        }
        pen.close();
    }
    if pen.open(4.0, (280.0, 490.0), 0.0) {
        pen.circle((84.0, 530.0), 40.0, c.accent.fade(0.45));
        pen.card(r(150.0, 436.0, 430.0, 546.0), 44.0, c.card);
        let typing = pen.since(4.0);
        for i in 0..3 {
            let lift = ((typing * 6.0 - i as f64 * 0.9).sin().max(0.0)) * 12.0;
            pen.circle((226.0 + 64.0 * i as f64, 491.0 - lift), 15.0, c.strong);
        }
        pen.close();
    }
}

fn browser(pen: &mut Pen) {
    let c = pen.paint;
    if pen.open(0.0, (500.0, 350.0), 0.0) {
        pen.card(r(60.0, 46.0, 940.0, 654.0), 28.0, c.card);
        for (i, dot) in [c.accent, c.line.mix(c.strong, 0.4), c.line]
            .iter()
            .enumerate()
        {
            pen.circle((112.0 + 34.0 * i as f64, 84.0), 10.0, *dot);
        }
        pen.rect(r(250.0, 68.0, 720.0, 100.0), 16.0, c.line);
        pen.rect(r(60.0, 122.0, 940.0, 124.0), 1.0, c.line);
        pen.close();
    }
    if pen.open(1.5, (300.0, 260.0), 0.0) {
        pen.rect(r(116.0, 170.0, 486.0, 208.0), 12.0, c.strong);
        pen.rect(r(116.0, 222.0, 420.0, 260.0), 12.0, c.strong);
        pen.line(116.0, 300.0, 460.0, c.line);
        pen.line(116.0, 330.0, 400.0, c.line);
        pen.rect(r(116.0, 372.0, 300.0, 428.0), 28.0, c.accent);
        pen.line(150.0, 400.0, 266.0, c.on_accent.fade(0.85));
        pen.close();
    }
    if pen.open(2.5, (712.0, 300.0), 0.0) {
        let block = r(540.0, 162.0, 884.0, 438.0);
        pen.rect(block, 20.0, c.deep);
        pen.items.push(Item::Clip(block));
        pen.circle((760.0, 250.0), 150.0, c.accent.fade(0.4));
        pen.circle((600.0, 440.0), 120.0, c.accent.fade(0.25));
        pen.close();
        pen.circle((712.0, 300.0), 48.0, c.card);
        pen.play((712.0, 300.0), 34.0, c.accent);
        pen.close();
    }
    for i in 0..3 {
        let x = 116.0 + 262.0 * i as f64;
        if pen.open(3.5 + 0.6 * i as f64, (x + 120.0, 548.0), 0.0) {
            pen.rect(
                r(x, 480.0, x + 240.0, 612.0),
                18.0,
                c.line.mix(c.card, 0.35),
            );
            pen.rect(
                r(x + 24.0, 504.0, x + 76.0, 556.0),
                14.0,
                c.accent.fade(0.5 + 0.25 * i as f64),
            );
            pen.line(x + 24.0, 584.0, x + 190.0, c.line);
            pen.close();
        }
    }
    // The pointer comes to the button and presses it.
    let p = pen.at(5.5);
    if p > 0.0 {
        let from = Point::new(560.0, 600.0);
        let to = Point::new(262.0, 410.0);
        let at = from.lerp(to, p.min(1.0));
        let pressed = pen.at(7.0).clamp(0.0, 1.0);
        if pressed > 0.0 {
            pen.circle(
                (to.x, to.y),
                20.0 + 50.0 * pressed,
                c.accent.fade(0.35 * (1.0 - pressed)),
            );
        }
        let mut arrow = BezPath::new();
        arrow.move_to(at);
        arrow.line_to(at + Vec2::new(0.0, 58.0));
        arrow.line_to(at + Vec2::new(15.0, 45.0));
        arrow.line_to(at + Vec2::new(28.0, 70.0));
        arrow.line_to(at + Vec2::new(38.0, 65.0));
        arrow.line_to(at + Vec2::new(26.0, 41.0));
        arrow.line_to(at + Vec2::new(44.0, 41.0));
        arrow.close_path();
        let outline = arrow.clone();
        pen.items.push(Item::Shape {
            path: Arc::new(outline),
            transform: Affine::scale_about(1.18, at),
            color: c.card,
        });
        pen.shape(arrow, c.strong.mix(Color::rgba(0, 0, 0, 255), 0.5));
    }
}
