// SPDX-License-Identifier: AGPL-3.0-only

use vello_cpu::kurbo::{Affine, Point, Rect, Vec2};

use super::icon::{icons, Icon};
use super::{Kit, Reveal};
use crate::draw::Item;
use crate::text::{Align, Block, Fonts};
use crate::Error;

const RISE: f64 = 0.45;
const DRAW: f64 = 0.35;
/// How bright the before is once the after is up.
const BEHIND: f64 = 0.55;

pub(crate) struct Compare {
    kit: Kit,
    sides: [Side; 2],
    arrow: (Point, Point),
    beats: Vec<f64>,
    pub(super) plate: Rect,
    size: f64,
}

struct Side {
    icon: Option<Icon>,
    icon_at: Point,
    label: Block,
    label_at: Point,
    words: Block,
    words_at: Point,
}

impl Compare {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        kit: Kit,
        before: &str,
        after: &str,
        labels: [&str; 2],
        icon_names: &[String],
        beats: &[f64],
        fonts: &mut Fonts,
    ) -> Result<Compare, Error> {
        let drawn = icons(icon_names, 2)?;
        let u = kit.u;
        let (pad_x, pad_y) = (56.0 * u, 46.0 * u);
        let size = if drawn[0].is_some() { 116.0 * u } else { 0.0 };
        let icon_gap = if size > 0.0 { 26.0 * u } else { 0.0 };
        let mut label_style = kit.body(30.0);
        label_style.weight = label_style.weight.max(600.0);
        label_style.tracking = 0.14;
        let mut words_style = kit.display(if kit.portrait() { 56.0 } else { 52.0 });
        words_style.leading = 1.08;
        let tall = kit.portrait();
        let room = if tall {
            kit.width * 0.86 - 2.0 * pad_x
        } else {
            ((kit.width * 0.8).min(1500.0 * u) - 2.0 * pad_x - 160.0 * u) / 2.0
        };
        let align = if tall { Align::Start } else { Align::Center };
        let set = |fonts: &mut Fonts, label: &str, words: &str| {
            (
                kit.fit(
                    fonts,
                    &label.trim().to_uppercase(),
                    &label_style,
                    room,
                    align,
                    true,
                ),
                kit.fit(fonts, words.trim(), &words_style, room, align, true),
            )
        };
        let labels = [
            if labels[0].trim().is_empty() {
                "Before"
            } else {
                labels[0]
            },
            if labels[1].trim().is_empty() {
                "After"
            } else {
                labels[1]
            },
        ];
        let (l0, w0) = set(fonts, labels[0], before);
        let (l1, w1) = set(fonts, labels[1], after);
        let column = |l: &Block, w: &Block| l.width.max(w.width).max(size);
        let block_h = |l: &Block, w: &Block| size + icon_gap + l.height + 14.0 * u + w.height;
        let (plate, sides, arrow);
        if tall {
            let gap = 110.0 * u;
            let width = column(&l0, &w0).max(column(&l1, &w1)).max(360.0 * u);
            let (h0, h1) = (block_h(&l0, &w0), block_h(&l1, &w1));
            let height = 2.0 * pad_y + h0 + gap + h1;
            plate = Rect::from_center_size(
                Point::new(kit.width / 2.0, kit.height * 0.47),
                (width + 2.0 * pad_x, height),
            );
            let x = plate.x0 + pad_x;
            let side = |icon: Option<Icon>, top: f64, label: Block, words: Block| {
                let label_at = Point::new(x, top + size + icon_gap);
                let words_at = Point::new(x, label_at.y + label.height + 14.0 * u);
                Side {
                    icon,
                    icon_at: Point::new(x + size / 2.0, top + size / 2.0),
                    label,
                    label_at,
                    words,
                    words_at,
                }
            };
            let top0 = plate.y0 + pad_y;
            let top1 = top0 + h0 + gap;
            // Under the icons, or the labels' first letters.
            let ax = if size > 0.0 {
                x + size / 2.0
            } else {
                x + 24.0 * u
            };
            arrow = (
                Point::new(ax, top0 + h0 + 22.0 * u),
                Point::new(ax, top1 - 22.0 * u),
            );
            let [i0, i1] = [drawn[0].clone(), drawn[1].clone()];
            sides = [side(i0, top0, l0, w0), side(i1, top1, l1, w1)];
        } else {
            let gap = 160.0 * u;
            let (c0, c1) = (column(&l0, &w0), column(&l1, &w1));
            let height = 2.0 * pad_y + block_h(&l0, &w0).max(block_h(&l1, &w1));
            plate = Rect::from_center_size(
                Point::new(kit.width / 2.0, kit.height / 2.0),
                (c0 + gap + c1 + 2.0 * pad_x, height),
            );
            let top = plate.y0 + pad_y;
            let side = |icon: Option<Icon>, mid: f64, label: Block, words: Block| {
                let label_at = Point::new(mid - label.width / 2.0, top + size + icon_gap);
                let words_at = Point::new(
                    mid - words.width / 2.0,
                    label_at.y + label.height + 14.0 * u,
                );
                Side {
                    icon,
                    icon_at: Point::new(mid, top + size / 2.0),
                    label,
                    label_at,
                    words,
                    words_at,
                }
            };
            let (m0, m1) = (plate.x0 + pad_x + c0 / 2.0, plate.x1 - pad_x - c1 / 2.0);
            let ay = if size > 0.0 {
                top + size / 2.0
            } else {
                plate.center().y
            };
            arrow = (
                Point::new(plate.x0 + pad_x + c0 + 34.0 * u, ay),
                Point::new(plate.x1 - pad_x - c1 - 34.0 * u, ay),
            );
            let [i0, i1] = [drawn[0].clone(), drawn[1].clone()];
            sides = [side(i0, m0, l0, w0), side(i1, m1, l1, w1)];
        }
        let beats = kit.beats(2, beats, 0.3, 1.0, RISE + 0.3);
        Ok(Compare {
            kit,
            sides,
            arrow,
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
        let start = (self.beats[1] - kit.k(DRAW)).max(self.beats[0] + kit.k(0.15));
        let drawn = kit.arrive(t, start, DRAW).clamp(0.0, 1.0);
        kit.arrow(
            &mut items,
            self.arrow.0,
            self.arrow.1,
            drawn,
            kit.look.ink.fade(0.55),
        );
        let after_up = kit.arrive(t, self.beats[1], 0.3).clamp(0.0, 1.0);
        for (i, side) in self.sides.iter().enumerate() {
            let beat = self.beats[i];
            let answer = i == 1;
            let bright = if answer {
                1.0
            } else {
                1.0 - (1.0 - BEHIND) * after_up
            };
            if let Some(icon) = &side.icon {
                items.push(Item::Group {
                    transform: Affine::IDENTITY,
                    opacity: bright,
                });
                kit.icon(
                    &mut items,
                    icon,
                    side.icon_at,
                    self.size,
                    kit.arrive(t, beat, RISE),
                    answer,
                );
                items.push(Item::Pop);
            }
            let label_color = if answer {
                kit.look.accent
            } else {
                kit.look.ink.fade(0.7 * bright)
            };
            Reveal {
                block: &side.label,
                origin: side.label_at,
                color: label_color,
                backing: surface,
            }
            .masked(&mut items, |_| kit.arrive(t, beat + 0.04, RISE));
            Reveal {
                block: &side.words,
                origin: side.words_at,
                color: kit.look.ink.fade(bright),
                backing: surface,
            }
            .masked(&mut items, |w| {
                kit.arrive(t, beat + 0.08 + 0.04 * w as f64, RISE)
            });
        }
        items.push(Item::Pop);
        items.push(Item::Pop);
        items
    }
}
