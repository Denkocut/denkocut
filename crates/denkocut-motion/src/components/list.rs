// SPDX-License-Identifier: AGPL-3.0-only

use vello_cpu::kurbo::{Affine, Point, Rect, Vec2};

use super::icon::Icon;
use super::{Kit, Reveal};
use crate::draw::Item;
use crate::text::{Align, Block, Fonts};

/// How long a point takes to come up, at pace 1.
const RISE: f64 = 0.45;
/// How bright a point is once a newer one is up.
const BEHIND: f64 = 0.6;

pub(crate) struct List {
    kit: Kit,
    title: Block,
    title_at: Point,
    rows: Vec<Row>,
    beats: Vec<f64>,
    /// With every point up.
    pub(super) plate: Rect,
    /// How much taller the plate is for each point after the first.
    steps: Vec<f64>,
}

struct Row {
    icon: Option<(Icon, Point, f64)>,
    number: Block,
    text: Block,
    number_at: Point,
    text_at: Point,
}

impl List {
    pub fn new(
        kit: Kit,
        items: &[String],
        title: &str,
        icons: Vec<Option<Icon>>,
        beats: &[f64],
        fonts: &mut Fonts,
    ) -> List {
        let u = kit.u;
        let (pad_x, pad_top, pad_bottom) = (52.0 * u, 40.0 * u, 44.0 * u);
        let left = kit.width * if kit.portrait() { 0.08 } else { 0.065 };
        let room = if kit.portrait() {
            kit.width - 2.0 * left - 2.0 * pad_x
        } else {
            (kit.width * 0.42).min(820.0 * u)
        };
        let mut title_style = kit.body(30.0);
        title_style.weight = title_style.weight.max(600.0);
        title_style.tracking = 0.14;
        let title = kit.fit(
            fonts,
            &title.trim().to_uppercase(),
            &title_style,
            room,
            Align::Start,
            true,
        );
        let mut text_style = kit.display(if kit.portrait() { 50.0 } else { 54.0 });
        text_style.leading = 1.1;
        let mut number_style = text_style.clone();
        number_style.tabular = true;
        number_style.weight = number_style.weight.max(600.0);
        let numbers: Vec<Block> = (1..=items.len())
            .map(|n| fonts.lay_out(&n.to_string(), &number_style, None, Align::Start))
            .collect();
        let icon_size = text_style.size * 1.3;
        let with_icons = icons.iter().any(Option::is_some);
        let column = if with_icons {
            icon_size * 1.24 + 24.0 * u
        } else {
            numbers.iter().map(|b| b.width).fold(0.0, f64::max) + 24.0 * u
        };
        let texts: Vec<Block> = items
            .iter()
            .map(|item| {
                kit.fit(
                    fonts,
                    item.trim(),
                    &text_style,
                    room - column,
                    Align::Start,
                    true,
                )
            })
            .collect();
        let width = texts
            .iter()
            .map(|b| column + b.width)
            .fold(title.width, f64::max)
            .max(360.0 * u);
        let title_gap = if title.words.is_empty() {
            0.0
        } else {
            title.height + 22.0 * u
        };
        let gap = 28.0 * u;
        let row_h = |b: &Block| {
            if with_icons {
                b.height.max(icon_size * 1.24)
            } else {
                b.height
            }
        };
        let rows_height: f64 =
            texts.iter().map(row_h).sum::<f64>() + gap * texts.len().saturating_sub(1) as f64;
        let height = pad_top + title_gap + rows_height + pad_bottom;
        // In the middle of the frame's height; on a phone's frame, kept
        // above where captions sit.
        let centre_y = if kit.portrait() {
            (kit.height * 0.5).min(kit.height * 0.63 - height / 2.0)
        } else {
            kit.height * 0.5
        };
        let plate = Rect::new(
            left,
            centre_y - height / 2.0,
            left + width + 2.0 * pad_x,
            centre_y + height / 2.0,
        );
        let title_at = Point::new(left + pad_x, plate.y0 + pad_top);
        let mut y = title_at.y + title_gap;
        let mut rows = Vec::new();
        let mut steps = Vec::new();
        for (i, ((number, text), icon)) in numbers.into_iter().zip(texts).zip(icons).enumerate() {
            let h = row_h(&text);
            if i > 0 {
                steps.push(gap + h);
            }
            let icon = icon.map(|ic| {
                let at = Point::new(left + pad_x + icon_size * 0.62, y + h / 2.0);
                (ic, at, icon_size)
            });
            rows.push(Row {
                icon,
                number_at: Point::new(left + pad_x, y),
                text_at: Point::new(left + pad_x + column, y + (h - text.height) / 2.0),
                number,
                text,
            });
            y += h + gap;
        }
        let beats = kit.beats(rows.len(), beats, 0.3, 0.55, RISE + 0.3);
        List {
            kit,
            title,
            title_at,
            rows,
            beats,
            plate,
            steps,
        }
    }

    pub fn draw(&self, t: f64) -> Vec<Item> {
        let kit = &self.kit;
        let u = kit.u;
        let mut items = vec![kit.group(t, self.plate.center(), Vec2::new(10.0 * u, 0.0), 0.0)];
        let p = kit.enter(t, 0.0, 0.5);
        if p <= 0.0 {
            items.push(Item::Pop);
            return items;
        }
        items.push(Item::Group {
            transform: Affine::translate((0.0, (1.0 - p) * 26.0 * u)),
            opacity: p.min(1.0),
        });
        // The plate holds the first point from the start and grows down to
        // take each one after it as it comes.
        let mut plate = self.plate;
        let left_out: f64 = self
            .steps
            .iter()
            .enumerate()
            .map(|(i, step)| step * (1.0 - kit.arrive(t, self.beats[i + 1], RISE).clamp(0.0, 1.0)))
            .sum();
        plate.y1 -= left_out;
        kit.plate(&mut items, plate, 1.0);
        let surface = Some(kit.look.surface);
        Reveal {
            block: &self.title,
            origin: self.title_at,
            color: kit.look.accent,
            backing: surface,
        }
        .masked(&mut items, |i| kit.enter(t, 0.1 + 0.03 * i as f64, 0.5));
        for (i, row) in self.rows.iter().enumerate() {
            let newer = self
                .beats
                .get(i + 1)
                .map_or(0.0, |b| kit.arrive(t, *b, 0.3).clamp(0.0, 1.0));
            let bright = 1.0 - (1.0 - BEHIND) * newer;
            let at = |_: usize| kit.arrive(t, self.beats[i], RISE);
            match &row.icon {
                Some((icon, centre, size)) => {
                    items.push(Item::Group {
                        transform: Affine::IDENTITY,
                        opacity: bright,
                    });
                    kit.icon(&mut items, icon, *centre, *size, at(0), false);
                    items.push(Item::Pop);
                }
                None => Reveal {
                    block: &row.number,
                    origin: row.number_at,
                    color: kit.look.accent.fade(bright),
                    backing: surface,
                }
                .masked(&mut items, at),
            }
            Reveal {
                block: &row.text,
                origin: row.text_at,
                color: kit.look.ink.fade(bright),
                backing: surface,
            }
            .masked(&mut items, |w| {
                kit.arrive(t, self.beats[i] + 0.04 * w as f64, RISE)
            });
        }
        items.push(Item::Pop);
        items.push(Item::Pop);
        items
    }
}
