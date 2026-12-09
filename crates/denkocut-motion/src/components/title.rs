// SPDX-License-Identifier: AGPL-3.0-only

use vello_cpu::kurbo::{Affine, Point, Rect, Vec2};

use super::icon::Icon;
use super::{Kit, Reveal};
use crate::draw::Item;
use crate::text::{Align, Block, Fonts};

pub(crate) struct Title {
    kit: Kit,
    kicker: Block,
    title: Block,
    pub(super) plate: Rect,
    kicker_at: Point,
    title_at: Point,
    rule: Rect,
    icon: Option<(Icon, Point, f64)>,
}

impl Title {
    pub fn new(
        kit: Kit,
        title: &str,
        kicker: &str,
        icon: Option<Icon>,
        fonts: &mut Fonts,
    ) -> Title {
        let u = kit.u;
        let (pad_x, pad_top, pad_bottom) = (64.0 * u, 44.0 * u, 50.0 * u);
        let room = if kit.portrait() {
            kit.width * 0.86 - 2.0 * pad_x
        } else {
            (kit.width * 0.72).min(1380.0 * u) - 2.0 * pad_x
        };
        let mut kicker_style = kit.body(30.0);
        kicker_style.weight = kicker_style.weight.max(600.0);
        kicker_style.tracking = 0.14;
        let kicker = kit.fit(
            fonts,
            &kicker.trim().to_uppercase(),
            &kicker_style,
            room,
            Align::Center,
            true,
        );
        let mut title_style = kit.display(if kit.portrait() { 96.0 } else { 104.0 });
        title_style.leading = 1.04;
        let title = kit.fit(fonts, title.trim(), &title_style, room, Align::Center, true);
        let rule_w = 136.0 * u;
        let width = title.width.max(kicker.width).max(rule_w);
        let kicker_gap = if kicker.words.is_empty() {
            0.0
        } else {
            18.0 * u
        };
        let rule_gap = 30.0 * u;
        let rule_h = 5.0 * u;
        let icon_size = 112.0 * u;
        let icon_h = if icon.is_some() {
            icon_size * 1.24 + 22.0 * u
        } else {
            0.0
        };
        let height = pad_top
            + icon_h
            + kicker.height
            + kicker_gap
            + title.height
            + rule_gap
            + rule_h
            + pad_bottom;
        let centre = Point::new(kit.width / 2.0, kit.height / 2.0);
        let plate = Rect::from_center_size(centre, (width + 2.0 * pad_x, height));
        let icon = icon.map(|i| {
            let at = Point::new(centre.x, plate.y0 + pad_top + icon_size * 0.62);
            (i, at, icon_size)
        });
        let kicker_at = Point::new(centre.x - kicker.width / 2.0, plate.y0 + pad_top + icon_h);
        let title_at = Point::new(
            centre.x - title.width / 2.0,
            kicker_at.y + kicker.height + kicker_gap,
        );
        let rule_y = title_at.y + title.height + rule_gap;
        let rule = Rect::new(
            centre.x - rule_w / 2.0,
            rule_y,
            centre.x + rule_w / 2.0,
            rule_y + rule_h,
        );
        Title {
            kit,
            kicker,
            title,
            plate,
            kicker_at,
            title_at,
            rule,
            icon,
        }
    }

    pub fn draw(&self, t: f64) -> Vec<Item> {
        let kit = &self.kit;
        let u = kit.u;
        let mut items = vec![kit.group(t, self.plate.center(), Vec2::ZERO, 0.025)];
        let p = kit.enter(t, 0.0, 0.5);
        if p > 0.0 {
            items.push(Item::Group {
                transform: Affine::translate((0.0, (1.0 - p) * 22.0 * u)),
                opacity: p.min(1.0),
            });
            kit.plate(&mut items, self.plate, 1.0);
            if let Some((icon, at, size)) = &self.icon {
                kit.icon(&mut items, icon, *at, *size, kit.enter(t, 0.05, 0.5), false);
            }
            let surface = Some(kit.look.surface);
            Reveal {
                block: &self.kicker,
                origin: self.kicker_at,
                color: kit.look.accent,
                backing: surface,
            }
            .masked(&mut items, |i| kit.enter(t, 0.1 + 0.03 * i as f64, 0.5));
            let step = 0.07;
            Reveal {
                block: &self.title,
                origin: self.title_at,
                color: kit.look.ink,
                backing: surface,
            }
            .masked(&mut items, |i| kit.enter(t, 0.18 + step * i as f64, 0.6));
            let after = 0.18 + step * self.title.words.len() as f64 + 0.1;
            let drawn = kit.enter(t, after, 0.6).clamp(0.0, 1.05);
            if drawn > 0.0 {
                let c = self.rule.center();
                items.push(Item::Plate {
                    rect: Rect::from_center_size(
                        c,
                        (self.rule.width() * drawn, self.rule.height()),
                    ),
                    radius: self.rule.height() / 2.0,
                    color: kit.look.accent,
                });
            }
            items.push(Item::Pop);
        }
        items.push(Item::Pop);
        items
    }
}
