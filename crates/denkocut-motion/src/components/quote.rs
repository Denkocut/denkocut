// SPDX-License-Identifier: AGPL-3.0-only

use vello_cpu::kurbo::{Affine, Point, Rect, Vec2};

use super::{Kit, Reveal};
use crate::draw::Item;
use crate::text::{Align, Block, Fonts};

pub(crate) struct Quote {
    kit: Kit,
    mark: Block,
    quote: Block,
    who: Block,
    pub(super) plate: Rect,
    mark_at: Point,
    quote_at: Point,
    who_at: Point,
}

fn bare(text: &str) -> &str {
    text.trim()
        .trim_start_matches(['"', '“', '«'])
        .trim_end_matches(['"', '”', '»'])
        .trim()
}

impl Quote {
    pub fn new(kit: Kit, quote: &str, who: &str, fonts: &mut Fonts) -> Quote {
        let u = kit.u;
        let (pad_x, pad_top, pad_bottom) = (64.0 * u, 34.0 * u, 48.0 * u);
        let room = if kit.portrait() {
            kit.width * 0.84 - 2.0 * pad_x
        } else {
            (kit.width * 0.6).min(1150.0 * u) - 2.0 * pad_x
        };
        let mut mark_style = kit.display(200.0);
        mark_style.leading = 1.0;
        let mark = fonts.lay_out("\u{201C}", &mark_style, None, Align::Start);
        let mut quote_style = kit.display(if kit.portrait() { 58.0 } else { 54.0 });
        quote_style.leading = 1.24;
        quote_style.italic = kit.look.italic_quotes;
        let quote = kit.fit(fonts, bare(quote), &quote_style, room, Align::Start, true);
        let who = who.trim().trim_start_matches(['-', '–', '—']).trim();
        let who_text = if who.is_empty() {
            String::new()
        } else {
            format!("\u{2014} {who}")
        };
        let who = kit.fit(fonts, &who_text, &kit.body(30.0), room, Align::Start, true);
        // The mark's glyph sits high in its line: only its top part takes room.
        let mark_room = mark.height * 0.42;
        let between = if who.words.is_empty() { 0.0 } else { 26.0 * u };
        let width = quote.width.max(who.width).max(mark.width);
        let height = pad_top + mark_room + quote.height + between + who.height + pad_bottom;
        let centre = Point::new(kit.width / 2.0, kit.height / 2.0);
        let plate = Rect::from_center_size(centre, (width + 2.0 * pad_x, height));
        let left = plate.x0 + pad_x;
        let mark_at = Point::new(
            left - 0.04 * mark.size,
            plate.y0 + pad_top - mark.height * 0.16,
        );
        let quote_at = Point::new(left, plate.y0 + pad_top + mark_room);
        let who_at = Point::new(left, quote_at.y + quote.height + between);
        Quote {
            kit,
            mark,
            quote,
            who,
            plate,
            mark_at,
            quote_at,
            who_at,
        }
    }

    pub fn draw(&self, t: f64) -> Vec<Item> {
        let kit = &self.kit;
        let u = kit.u;
        let mut items = vec![kit.group(t, self.plate.center(), Vec2::ZERO, 0.02)];
        let p = kit.enter(t, 0.0, 0.5);
        if p > 0.0 {
            items.push(Item::Group {
                transform: Affine::translate((0.0, (1.0 - p) * 22.0 * u)),
                opacity: p.min(1.0),
            });
            kit.plate(&mut items, self.plate, 1.0);
            let surface = Some(kit.look.surface);
            let m = kit.enter(t, 0.05, 0.55);
            if m > 0.0 {
                let centre =
                    self.mark_at + Vec2::new(self.mark.width / 2.0, self.mark.height / 2.0);
                items.push(Item::Group {
                    transform: Affine::scale_about(0.82 + 0.18 * m, centre),
                    opacity: m.min(1.0),
                });
                for word in &self.mark.words {
                    items.push(Item::Word {
                        word: word.clone(),
                        offset: self.mark_at.to_vec2(),
                        color: kit.look.accent,
                        backing: surface,
                        size: self.mark.size,
                        weight: self.mark.weight,
                        decor: true,
                    });
                }
                items.push(Item::Pop);
            }
            let n = self.quote.words.len().max(1) as f64;
            let step = (1.4 / n).min(0.06);
            Reveal {
                block: &self.quote,
                origin: self.quote_at,
                color: kit.look.ink,
                backing: surface,
            }
            .soft(&mut items, 12.0 * u, |i| {
                kit.enter(t, 0.2 + step * i as f64, 0.4)
            });
            let after = 0.2 + step * n + 0.1;
            Reveal {
                block: &self.who,
                origin: self.who_at,
                color: kit.look.accent,
                backing: surface,
            }
            .masked(&mut items, |i| kit.enter(t, after + 0.03 * i as f64, 0.5));
            items.push(Item::Pop);
        }
        items.push(Item::Pop);
        items
    }
}
