use std::sync::Arc;

use vello_cpu::kurbo::{Affine, BezPath, Circle, Point, Rect, Shape};

use super::art::{Art, Paint};
use super::phrase::Phrase;
use super::Kit;
use crate::apps;
use crate::draw::Item;
use crate::text::{Align, Fonts};
use crate::{Error, Place};

pub(crate) struct Stage {
    kit: Kit,
    headline: Phrase,
    art: Art,
    art_area: Rect,
    paint: Paint,
    /// The headline and the illustration are on the right, the speaker on
    /// the left.
    right: bool,
    dots: Arc<BezPath>,
    /// Where the speaker stands.
    disc: (Point, f64),
    pub(super) plate: Rect,
}

impl Stage {
    pub fn new(
        kit: Kit,
        headline: &str,
        marked: &str,
        art: &str,
        beats: &[f64],
        place: Place,
        fonts: &mut Fonts,
    ) -> Result<Stage, Error> {
        let look = &kit.look;
        let paint = Paint::new(look.ink, look.accent, look.surface);
        let art = Art::new(art, paint)?;
        let (w, h, u) = (kit.width, kit.height, kit.u);
        let tall = kit.portrait();
        let right = place == Place::Right && !tall;
        let margin = if tall { w * 0.08 } else { w * 0.06 };
        let column = if tall { w - 2.0 * margin } else { w * 0.45 };
        let left = if right { w - margin - column } else { margin };
        let (top, bottom) = if apps::cover(w, h) {
            // Its letters start a little above it, and it grows 3% while it holds.
            (h * (apps::TOP + 0.02), h * 0.56)
        } else if tall {
            (h * 0.08, h * 0.56)
        } else {
            (h * 0.1, h * 0.8)
        };
        let mut style = kit.display(if tall { 84.0 } else { 92.0 });
        style.leading = 1.04;
        let block = kit.fit(fonts, headline.trim(), &style, column, Align::Start, true);
        let art_top = top + block.height + 40.0 * u;
        let headline = Phrase::set(
            kit.clone(),
            block,
            Point::new(left, top),
            marked,
            beats,
            0.2,
            false,
        );
        let mut dots = BezPath::new();
        let step = 40.0 * u;
        let (cols, rows) = ((w / step).ceil() as usize, (h / step).ceil() as usize);
        for i in 0..=cols {
            for j in 0..=rows {
                let centre = (i as f64 * step + step / 2.0, j as f64 * step + step / 2.0);
                dots.extend(Circle::new(centre, 1.8 * u).path_elements(0.1));
            }
        }
        let disc = if tall {
            (Point::new(w * 0.5, h * 0.8), w * 0.36)
        } else if right {
            (Point::new(w * 0.27, h * 0.58), h * 0.34)
        } else {
            (Point::new(w * 0.73, h * 0.58), h * 0.34)
        };
        Ok(Stage {
            art,
            art_area: Rect::new(left, art_top, left + column, bottom),
            paint,
            right,
            dots: Arc::new(dots),
            disc,
            plate: Rect::new(left, top, left + column, bottom),
            headline,
            kit,
        })
    }

    pub fn draw(&self, t: f64) -> Vec<Item> {
        let kit = &self.kit;
        let (w, h, u) = (kit.width, kit.height, kit.u);
        let c = self.paint;
        // A moment late, so the first frame, blur and all, is the shot alone.
        let wipe = kit.enter(t, 0.03, 0.45).clamp(0.0, 1.0);
        if wipe <= 0.0 {
            return Vec::new();
        }
        let mut items = vec![Item::Group {
            transform: Affine::IDENTITY,
            opacity: 1.0 - kit.exit(t),
        }];
        let reach = w * wipe;
        let swept = if self.right {
            Rect::new(w - reach, 0.0, w, h)
        } else {
            Rect::new(0.0, 0.0, reach, h)
        };
        items.push(Item::Clip(swept));
        items.push(Item::Plate {
            rect: Rect::new(0.0, 0.0, w, h),
            radius: 0.0,
            color: c.backdrop,
        });
        items.push(Item::Shape {
            path: self.dots.clone(),
            transform: Affine::IDENTITY,
            color: c.backdrop.mix(kit.look.ink.opaque(), 0.1),
        });
        let (centre, radius) = self.disc;
        let grow = kit.enter(t, 0.12, 0.6).max(0.0);
        if grow > 0.0 {
            let disc = Circle::new(centre, radius * grow).to_path(0.1);
            items.push(Item::Shape {
                path: Arc::new(disc),
                transform: Affine::IDENTITY,
                color: c.accent,
            });
            // A ring a little way out, drawn as a disc with a hole: its
            // inner edge runs the other way round.
            let ring = kit.enter(t, 0.3, 0.7).max(0.0);
            if ring > 0.0 {
                let outer = radius * (1.06 + 0.1 * ring);
                let mut path = Circle::new(centre, outer).to_path(0.1);
                path.extend(
                    Circle::new(centre, outer - 3.0 * u)
                        .to_path(0.1)
                        .reverse_subpaths(),
                );
                items.push(Item::Shape {
                    path: Arc::new(path),
                    transform: Affine::IDENTITY,
                    color: c.accent.fade(0.5 * ring.min(1.0)),
                });
            }
        }
        items.push(Item::Pop);
        if wipe < 1.0 {
            let edge = if self.right { w - reach } else { reach };
            items.push(Item::Plate {
                rect: Rect::new(edge - 6.0 * u, 0.0, edge + 6.0 * u, h),
                radius: 0.0,
                color: c.accent,
            });
        }
        let align = match (kit.portrait(), self.right) {
            (true, _) => 0.5,
            (false, true) => 1.0,
            (false, false) => 0.0,
        };
        self.art
            .draw(kit, self.art_area, align, t, kit.k(0.35), &mut items);
        items.push(Item::Pop);
        items.extend(self.headline.draw(t));
        items
    }
}
