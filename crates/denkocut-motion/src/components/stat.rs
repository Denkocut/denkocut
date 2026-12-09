// SPDX-License-Identifier: AGPL-3.0-only
//! On the left, so the speaker stays in view.

use vello_cpu::kurbo::{Point, Rect, Vec2};

use super::{Kit, Reveal};
use crate::draw::Item;
use crate::ease::{progress, Ease};
use crate::text::{Align, Block, Fonts, Style};

/// A number inside text ("$1.2M", "42%", "10,000 users").
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Number {
    prefix: String,
    pub value: f64,
    suffix: String,
    decimals: usize,
    grouped: bool,
}

pub(crate) fn parse(text: &str) -> Option<Number> {
    let text = text.trim();
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let (prefix, rest) = text.split_at(start);
    let b = rest.as_bytes();
    let mut end = b.iter().take_while(|c| c.is_ascii_digit()).count();
    let mut grouped = false;
    // Thousands written with commas: 1,234,567 (never 12,34).
    if end <= 3 {
        while end + 4 <= b.len()
            && b[end] == b','
            && b[end + 1..end + 4].iter().all(u8::is_ascii_digit)
            && b.get(end + 4).is_none_or(|c| !c.is_ascii_digit())
        {
            end += 4;
            grouped = true;
        }
    }
    let whole: String = rest[..end].chars().filter(|c| *c != ',').collect();
    let mut suffix = &rest[end..];
    let mut fraction = "";
    if let Some(after) = suffix.strip_prefix('.') {
        let n = after.bytes().take_while(u8::is_ascii_digit).count();
        if n > 0 {
            fraction = &after[..n];
            suffix = &after[n..];
        }
    }
    let value: f64 = if fraction.is_empty() {
        whole.parse().ok()?
    } else {
        format!("{whole}.{fraction}").parse().ok()?
    };
    Some(Number {
        prefix: prefix.to_string(),
        value,
        suffix: suffix.to_string(),
        decimals: fraction.len(),
        grouped,
    })
}

/// Written as the original is; at 1, exactly the original.
pub(crate) fn format(n: &Number, fraction: f64) -> String {
    let fixed = format!("{:.*}", n.decimals, n.value * fraction.clamp(0.0, 1.0));
    let (whole, dec) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let whole = if n.grouped {
        let digits: Vec<char> = whole.chars().collect();
        let mut out = String::new();
        for (i, c) in digits.iter().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(*c);
        }
        out
    } else {
        whole.to_string()
    };
    let dot = if dec.is_empty() { "" } else { "." };
    format!("{}{whole}{dot}{dec}{}", n.prefix, n.suffix)
}

pub(crate) struct Stat {
    kit: Kit,
    value: String,
    number: Option<Number>,
    style: Style,
    label: Block,
    pub(super) plate: Rect,
    number_at: Point,
    label_at: Point,
    bar: Rect,
    /// How far the bar fills: the percentage, or all the way.
    fill: f64,
}

impl Stat {
    pub fn new(kit: Kit, value: &str, label: &str, fonts: &mut Fonts) -> Stat {
        let u = kit.u;
        let (pad_x, pad_top, pad_bottom) = (52.0 * u, 40.0 * u, 46.0 * u);
        let left = kit.width * if kit.portrait() { 0.08 } else { 0.065 };
        let room = if kit.portrait() {
            kit.width - 2.0 * left - 2.0 * pad_x
        } else {
            (kit.width * 0.42).min(820.0 * u)
        };
        let number = parse(value);
        let mut style = kit.display(156.0);
        style.leading = 1.0;
        style.tabular = true;
        style.tracking = style.tracking.min(-0.02);
        // The final value sets the size: drawn on one line, so shrunk until
        // that line fits.
        let line = fonts.lay_out(value.trim(), &style, None, Align::Start);
        if line.width > room {
            style.size *= room / line.width * 0.98;
        }
        let full = fonts.lay_out(value.trim(), &style, None, Align::Start);
        let label = kit.fit(
            fonts,
            label.trim(),
            &kit.body(34.0),
            full.width.max(520.0 * u).min(room),
            Align::Start,
            true,
        );
        let width = full.width.max(label.width).max(360.0 * u);
        let gap = if label.words.is_empty() {
            0.0
        } else {
            12.0 * u
        };
        let bar_h = 8.0 * u;
        let height = pad_top + full.height + gap + label.height + 30.0 * u + bar_h + pad_bottom;
        let centre_y = kit.height * if kit.portrait() { 0.64 } else { 0.5 };
        let plate = Rect::new(
            left,
            centre_y - height / 2.0,
            left + width + 2.0 * pad_x,
            centre_y + height / 2.0,
        );
        let number_at = Point::new(left + pad_x, plate.y0 + pad_top);
        let label_at = Point::new(left + pad_x, number_at.y + full.height + gap);
        let bar_y = label_at.y + label.height + 30.0 * u;
        let bar = Rect::new(left + pad_x, bar_y, left + pad_x + width, bar_y + bar_h);
        let fill = match &number {
            Some(n) if n.suffix.trim_start().starts_with('%') && n.value <= 100.0 => {
                n.value / 100.0
            }
            _ => 1.0,
        };
        Stat {
            kit,
            value: value.trim().to_string(),
            number,
            style,
            label,
            plate,
            number_at,
            label_at,
            bar,
            fill,
        }
    }

    pub fn draw(&self, t: f64, fonts: &mut Fonts) -> Vec<Item> {
        let kit = &self.kit;
        let u = kit.u;
        let mut items = vec![kit.group(t, self.plate.center(), Vec2::new(10.0 * u, 0.0), 0.0)];
        let p = kit.enter(t, 0.0, 0.5);
        if p > 0.0 {
            items.push(Item::Group {
                transform: vello_cpu::kurbo::Affine::translate((0.0, (1.0 - p) * 26.0 * u)),
                opacity: p.min(1.0),
            });
            kit.plate(&mut items, self.plate, 1.0);
            let surface = Some(kit.look.surface);
            let counted = Ease::LAND.at(progress(kit.on_frame(t), kit.k(0.1), kit.k(1.3)));
            let shown = match &self.number {
                Some(n) => format(n, counted),
                None => self.value.clone(),
            };
            let number = fonts.lay_out(&shown, &self.style, None, Align::Start);
            Reveal {
                block: &number,
                origin: self.number_at,
                color: kit.look.accent,
                backing: surface,
            }
            .masked(&mut items, |_| kit.enter(t, 0.08, 0.55));
            Reveal {
                block: &self.label,
                origin: self.label_at,
                color: kit.look.ink.fade(0.86),
                backing: surface,
            }
            .masked(&mut items, |i| kit.enter(t, 0.28 + 0.05 * i as f64, 0.5));
            let radius = self.bar.height() / 2.0;
            let grow = Ease::LAND.at(progress(t, kit.k(0.4), kit.k(1.1)));
            items.push(Item::Plate {
                rect: self.bar,
                radius,
                color: kit.look.ink.fade(0.16 * kit.enter(t, 0.3, 0.4).min(1.0)),
            });
            if grow > 0.0 {
                let mut filled = self.bar;
                filled.x1 =
                    filled.x0 + (self.bar.width() * self.fill * grow).max(self.bar.height());
                items.push(Item::Plate {
                    rect: filled,
                    radius,
                    color: kit.look.accent,
                });
            }
            items.push(Item::Pop);
        }
        items.push(Item::Pop);
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_count_up_written_as_given() {
        let n = parse("$1.2M").unwrap();
        assert_eq!(
            (n.prefix.as_str(), n.value, n.suffix.as_str(), n.decimals),
            ("$", 1.2, "M", 1)
        );
        assert_eq!(format(&n, 1.0), "$1.2M");
        assert_eq!(format(&n, 0.5), "$0.6M");
        assert_eq!(format(&n, 0.0), "$0.0M");
        let users = parse("10,000 users").unwrap();
        assert_eq!(format(&users, 1.0), "10,000 users");
        assert_eq!(format(&users, 0.25), "2,500 users");
        assert_eq!(format(&users, 0.05), "500 users");
        let plain = parse("10000 users").unwrap();
        assert_eq!(
            format(&plain, 1.0),
            "10000 users",
            "not grouped unless written so"
        );
        let pct = parse("40%").unwrap();
        assert_eq!(format(&pct, 0.5), "20%");
        assert_eq!(format(&parse("1,234,567").unwrap(), 1.0), "1,234,567");
        // A comma that isn't a thousands separator ends the number.
        let odd = parse("12,34").unwrap();
        assert_eq!((odd.value, odd.suffix.as_str()), (12.0, ",34"));
        assert_eq!(parse("Fast"), None);
        assert_eq!(format(&parse("x2.50y").unwrap(), 1.0), "x2.50y");
    }
}
