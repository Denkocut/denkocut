// SPDX-License-Identifier: AGPL-3.0-only

use vello_cpu::kurbo::{Affine, Point, Rect, Vec2};

use super::icon::{icons, Icon};
use super::{Kit, Reveal};
use crate::draw::Item;
use crate::text::{Align, Block, Fonts};
use crate::Error;

/// How long a step takes to come up, at pace 1.
const RISE: f64 = 0.45;
/// How long an arrow takes to draw on, at pace 1; it ends on its step.
const DRAW: f64 = 0.35;

pub(crate) struct Flow {
    kit: Kit,
    title: Block,
    title_at: Point,
    steps: Vec<Step>,
    arrows: Vec<(Point, Point)>,
    beats: Vec<f64>,
    pub(super) plate: Rect,
    size: f64,
}

struct Step {
    icon: Option<Icon>,
    number: Block,
    centre: Point,
    label: Block,
    label_at: Point,
}

impl Flow {
    pub fn new(
        kit: Kit,
        steps: &[String],
        icon_names: &[String],
        heading: &str,
        beats: &[f64],
        fonts: &mut Fonts,
    ) -> Result<Flow, Error> {
        let n = steps.len();
        if !(2..=4).contains(&n) {
            return Err(Error::Invalid("a flow has 2 to 4 steps".into()));
        }
        let drawn = icons(icon_names, n)?;
        let u = kit.u;
        let (pad_x, pad_top, pad_bottom) = (56.0 * u, 44.0 * u, 48.0 * u);
        let size = if kit.portrait() { 116.0 * u } else { 128.0 * u };
        let gap = if kit.portrait() { 84.0 * u } else { 92.0 * u };
        let mut title_style = kit.body(30.0);
        title_style.weight = title_style.weight.max(600.0);
        title_style.tracking = 0.14;
        let mut label_style = kit.display(if kit.portrait() { 46.0 } else { 40.0 });
        label_style.leading = 1.1;
        let mut number_style = kit.display(44.0);
        number_style.tabular = true;
        number_style.weight = number_style.weight.max(600.0);
        let number = |fonts: &mut Fonts, i: usize| {
            fonts.lay_out(&(i + 1).to_string(), &number_style, None, Align::Start)
        };

        let mut out = Vec::with_capacity(n);
        let mut arrows = Vec::new();
        let (plate, title, title_at): (Rect, Block, Point);
        if kit.portrait() {
            let room = kit.width * 0.86 - 2.0 * pad_x;
            let words_x = size + 32.0 * u;
            title = kit.fit(
                fonts,
                &heading.trim().to_uppercase(),
                &title_style,
                room,
                Align::Start,
                true,
            );
            let labels: Vec<Block> = steps
                .iter()
                .map(|s| {
                    kit.fit(
                        fonts,
                        s.trim(),
                        &label_style,
                        room - words_x,
                        Align::Start,
                        true,
                    )
                })
                .collect();
            let widest = labels.iter().map(|b| b.width).fold(0.0, f64::max);
            let width = (words_x + widest).max(title.width).max(360.0 * u);
            let title_gap = if title.words.is_empty() {
                0.0
            } else {
                title.height + 28.0 * u
            };
            let rows: Vec<f64> = labels.iter().map(|b| b.height.max(size)).collect();
            let height =
                pad_top + title_gap + rows.iter().sum::<f64>() + gap * (n - 1) as f64 + pad_bottom;
            plate = Rect::from_center_size(
                Point::new(kit.width / 2.0, kit.height * 0.47),
                (width + 2.0 * pad_x, height),
            );
            title_at = Point::new(plate.x0 + pad_x, plate.y0 + pad_top);
            let mut y = title_at.y + title_gap;
            for (i, (label, row)) in labels.into_iter().zip(&rows).enumerate() {
                let centre = Point::new(plate.x0 + pad_x + size / 2.0, y + row / 2.0);
                let label_at =
                    Point::new(plate.x0 + pad_x + words_x, y + (row - label.height) / 2.0);
                if i > 0 {
                    let above: &Step = &out[i - 1];
                    arrows.push((
                        Point::new(centre.x, above.centre.y + size * 0.62 + 10.0 * u),
                        Point::new(centre.x, centre.y - size * 0.62 - 10.0 * u),
                    ));
                }
                out.push(Step {
                    icon: drawn[i].clone(),
                    number: number(fonts, i),
                    centre,
                    label,
                    label_at,
                });
                y += row + gap;
            }
        } else {
            let room = (kit.width * 0.86).min(1600.0 * u) - 2.0 * pad_x;
            let column = ((room - gap * (n - 1) as f64) / n as f64).min(340.0 * u);
            title = kit.fit(
                fonts,
                &heading.trim().to_uppercase(),
                &title_style,
                room,
                Align::Center,
                true,
            );
            let labels: Vec<Block> = steps
                .iter()
                .map(|s| kit.fit(fonts, s.trim(), &label_style, column, Align::Center, true))
                .collect();
            let column = labels.iter().map(|b| b.width).fold(size * 1.3, f64::max);
            let tallest = labels.iter().map(|b| b.height).fold(0.0, f64::max);
            let across = column * n as f64 + gap * (n - 1) as f64;
            let width = across.max(title.width);
            let title_gap = if title.words.is_empty() {
                0.0
            } else {
                title.height + 30.0 * u
            };
            let height = pad_top + title_gap + size + 28.0 * u + tallest + pad_bottom;
            plate = Rect::from_center_size(
                Point::new(kit.width / 2.0, kit.height / 2.0),
                (width + 2.0 * pad_x, height),
            );
            title_at = Point::new(kit.width / 2.0 - title.width / 2.0, plate.y0 + pad_top);
            let left = kit.width / 2.0 - across / 2.0;
            let icon_y = title_at.y + title_gap + size / 2.0;
            for (i, label) in labels.into_iter().enumerate() {
                let x = left + column * (i as f64 + 0.5) + gap * i as f64;
                let centre = Point::new(x, icon_y);
                let label_at = Point::new(x - label.width / 2.0, icon_y + size / 2.0 + 28.0 * u);
                if i > 0 {
                    let before = out[i - 1].centre;
                    let reach = size * 0.62 + 14.0 * u;
                    arrows.push((
                        Point::new(before.x + reach, icon_y),
                        Point::new(x - reach, icon_y),
                    ));
                }
                out.push(Step {
                    icon: drawn[i].clone(),
                    number: number(fonts, i),
                    centre,
                    label,
                    label_at,
                });
            }
        }
        let beats = kit.beats(n, beats, 0.3, 0.7, RISE + 0.3);
        Ok(Flow {
            kit,
            title,
            title_at,
            steps: out,
            arrows,
            beats,
            plate,
            size,
        })
    }

    pub fn draw(&self, t: f64) -> Vec<Item> {
        let kit = &self.kit;
        let u = kit.u;
        let mut items = vec![kit.group(t, self.plate.center(), Vec2::ZERO, 0.02)];
        let p = kit.enter(t, 0.0, 0.5);
        if p <= 0.0 {
            items.push(Item::Pop);
            return items;
        }
        items.push(Item::Group {
            transform: Affine::translate((0.0, (1.0 - p) * 24.0 * u)),
            opacity: p.min(1.0),
        });
        kit.plate(&mut items, self.plate, 1.0);
        let surface = Some(kit.look.surface);
        Reveal {
            block: &self.title,
            origin: self.title_at,
            color: kit.look.accent,
            backing: surface,
        }
        .masked(&mut items, |i| kit.enter(t, 0.1 + 0.03 * i as f64, 0.5));
        for (i, (from, to)) in self.arrows.iter().enumerate() {
            // Drawn on so it reaches the next step as that step is said.
            let start = (self.beats[i + 1] - kit.k(DRAW)).max(self.beats[i] + kit.k(0.15));
            let drawn = kit.arrive(t, start, DRAW).clamp(0.0, 1.0);
            kit.arrow(&mut items, *from, *to, drawn, kit.look.ink.fade(0.55));
        }
        let last = self.steps.len() - 1;
        for (i, step) in self.steps.iter().enumerate() {
            let at = |_: usize| kit.arrive(t, self.beats[i], RISE);
            let came = at(0);
            match &step.icon {
                Some(icon) => kit.icon(&mut items, icon, step.centre, self.size, came, i == last),
                None if came > 0.0 => {
                    let disc = vello_cpu::kurbo::Circle::new(step.centre, self.size * 0.5);
                    items.push(Item::Group {
                        transform: Affine::scale_about(0.86 + 0.14 * came, step.centre),
                        opacity: came.min(1.0),
                    });
                    items.push(Item::Shape {
                        path: std::sync::Arc::new(vello_cpu::kurbo::Shape::to_path(&disc, 0.1)),
                        transform: Affine::IDENTITY,
                        color: kit.look.accent.fade(0.14),
                    });
                    let number_at =
                        step.centre - Vec2::new(step.number.width / 2.0, step.number.height / 2.0);
                    let color = if i == last {
                        kit.look.accent
                    } else {
                        kit.look.ink
                    };
                    Reveal {
                        block: &step.number,
                        origin: number_at,
                        color,
                        backing: surface,
                    }
                    .masked(&mut items, |_| 1.0);
                    items.push(Item::Pop);
                }
                None => {}
            }
            Reveal {
                block: &step.label,
                origin: step.label_at,
                color: kit.look.ink,
                backing: surface,
            }
            .masked(&mut items, |w| {
                kit.arrive(t, self.beats[i] + 0.05 + 0.04 * w as f64, RISE)
            });
        }
        items.push(Item::Pop);
        items.push(Item::Pop);
        items
    }
}
