// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::Arc;

use vello_cpu::kurbo::{Affine, Point, Rect, RoundedRect, Shape, Vec2};

use super::stat::{format, parse, Number};
use super::{Kit, Reveal};
use crate::draw::Item;
use crate::ease::{progress, Ease};
use crate::text::{Align, Block, Fonts, Style};
use crate::Error;

const RISE: f64 = 0.45;
/// How long a bar takes to grow, at pace 1.
const GROW: f64 = 0.9;

/// One bar: what it measures and its value, written as it should end
/// ("2025", "$85k").
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Bar {
    pub label: String,
    pub value: String,
}

/// The number in a bar's value, when it has one that a bar can show: zero
/// or more.
pub fn chart_value(value: &str) -> Option<f64> {
    parse(value)
        .map(|n| n.value)
        .filter(|v| v.is_finite() && *v >= 0.0)
}

pub(crate) struct Chart {
    kit: Kit,
    title: Block,
    title_at: Point,
    rows: Vec<Row>,
    beats: Vec<f64>,
    value_style: Style,
    pub(super) plate: Rect,
}

struct Row {
    label: Block,
    label_at: Point,
    number: Number,
    /// The bar at its full length.
    bar: Rect,
}

impl Chart {
    pub fn new(
        kit: Kit,
        bars: &[Bar],
        title: &str,
        beats: &[f64],
        fonts: &mut Fonts,
    ) -> Result<Chart, Error> {
        if !(2..=6).contains(&bars.len()) {
            return Err(Error::Invalid("a chart has 2 to 6 bars".into()));
        }
        let numbers = bars
            .iter()
            .map(|b| {
                parse(&b.value)
                    .filter(|n| n.value.is_finite() && n.value >= 0.0)
                    .ok_or_else(|| {
                        Error::Invalid(format!(
                            "a bar's value is a number of zero or more: \"{}\" isn't",
                            b.value
                        ))
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let u = kit.u;
        let (pad_x, pad_top, pad_bottom) = (52.0 * u, 40.0 * u, 46.0 * u);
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
        let label_style = kit.body(34.0);
        let mut value_style = kit.display(44.0);
        value_style.tabular = true;
        value_style.weight = value_style.weight.max(600.0);
        // Room at the end of the longest bar for the widest value.
        let widest = bars
            .iter()
            .map(|b| {
                fonts
                    .lay_out(b.value.trim(), &value_style, None, Align::Start)
                    .width
            })
            .fold(0.0, f64::max);
        let track = (room - widest - 20.0 * u).max(160.0 * u);
        let most = numbers.iter().map(|n| n.value).fold(0.0, f64::max);
        let bar_h = 30.0 * u;
        let title_gap = if title.words.is_empty() {
            0.0
        } else {
            title.height + 26.0 * u
        };
        let x = left + pad_x;
        let mut y = pad_top + title_gap;
        let mut rows = Vec::new();
        for (bar, number) in bars.iter().zip(numbers) {
            let label = kit.fit(
                fonts,
                bar.label.trim(),
                &label_style,
                room,
                Align::Start,
                true,
            );
            let label_at = Point::new(x, y);
            let top = y + label.height + 10.0 * u;
            let share = if most > 0.0 { number.value / most } else { 0.0 };
            // Every bar shows, however small: at least its own height.
            let length = (track * share).max(bar_h);
            rows.push(Row {
                label,
                label_at,
                number,
                bar: Rect::new(x, top, x + length, top + bar_h),
            });
            y = top + bar_h + 26.0 * u;
        }
        let height = y - 26.0 * u + pad_bottom;
        let width = room.max(title.width);
        let centre_y = if kit.portrait() {
            (kit.height * 0.5).min(kit.height * 0.63 - height / 2.0)
        } else {
            kit.height * 0.5
        };
        let top = centre_y - height / 2.0;
        let plate = Rect::new(left, top, left + width + 2.0 * pad_x, top + height);
        for r in &mut rows {
            r.label_at.y += top;
            r.bar = r.bar + Vec2::new(0.0, top);
        }
        let title_at = Point::new(x, top + pad_top);
        let beats = kit.beats(rows.len(), beats, 0.3, 0.5, GROW);
        Ok(Chart {
            kit,
            title,
            title_at,
            rows,
            beats,
            value_style,
            plate,
        })
    }

    pub fn draw(&self, t: f64, fonts: &mut Fonts) -> Vec<Item> {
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
        kit.plate(&mut items, self.plate, 1.0);
        let surface = Some(kit.look.surface);
        Reveal {
            block: &self.title,
            origin: self.title_at,
            color: kit.look.accent,
            backing: surface,
        }
        .masked(&mut items, |i| kit.enter(t, 0.1 + 0.03 * i as f64, 0.5));
        let last = self.rows.len() - 1;
        for (i, row) in self.rows.iter().enumerate() {
            let beat = self.beats[i];
            // The label leads its bar a little: the eye is ready for it.
            Reveal {
                block: &row.label,
                origin: row.label_at,
                color: kit.look.ink.fade(0.86),
                backing: surface,
            }
            .masked(&mut items, |w| {
                kit.arrive(t, (beat - 0.2).max(0.0) + 0.04 * w as f64, RISE)
            });
            let grown = Ease::LAND.at(progress(kit.on_frame(t), beat, kit.k(GROW)));
            if grown <= 0.0 {
                continue;
            }
            let full = row.bar;
            let mut bar = full;
            bar.x1 = bar.x0 + (full.width() * grown).max(full.height() * grown.min(1.0));
            let color = if i == last {
                kit.look.accent
            } else {
                kit.look.ink.fade(0.38)
            };
            items.push(Item::Shape {
                path: Arc::new(RoundedRect::from_rect(bar, full.height() * 0.22).to_path(0.05)),
                transform: Affine::IDENTITY,
                color,
            });
            let shown = format(&row.number, grown);
            let value = fonts.lay_out(&shown, &self.value_style, None, Align::Start);
            let at = Point::new(bar.x1 + 16.0 * u, full.center().y - value.height / 2.0);
            let value_color = if i == last {
                kit.look.accent
            } else {
                kit.look.ink
            };
            Reveal {
                block: &value,
                origin: at,
                color: value_color,
                backing: surface,
            }
            .soft(&mut items, 0.0, |_| grown.min(1.0));
        }
        items.push(Item::Pop);
        items.push(Item::Pop);
        items
    }
}
