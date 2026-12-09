// SPDX-License-Identifier: AGPL-3.0-only

use vello_cpu::kurbo::{Point, Rect, Vec2};

use super::{Kit, Reveal};
use crate::draw::Item;
use crate::text::{Align, Block, Fonts};

pub(crate) struct Lower {
    kit: Kit,
    name: Block,
    role: Block,
    pub(super) plate: Rect,
    bar: Rect,
    name_at: Point,
    role_at: Point,
}

impl Lower {
    pub fn new(kit: Kit, name: &str, role: &str, fonts: &mut Fonts) -> Lower {
        let u = kit.u;
        let (inset, bar_w, gap) = (18.0 * u, 5.0 * u, 20.0 * u);
        let (pad_left, pad_right, pad_top, pad_bottom) =
            (inset + bar_w + gap, 40.0 * u, 24.0 * u, 26.0 * u);
        let left = kit.width * if kit.portrait() { 0.07 } else { 0.065 };
        let room = kit.width * if kit.portrait() { 0.84 } else { 0.56 } - pad_left - pad_right;
        let mut name_style = kit.display(54.0);
        name_style.leading = 1.08;
        let name = kit.fit(fonts, name.trim(), &name_style, room, Align::Start, true);
        let role = kit.fit(
            fonts,
            role.trim(),
            &kit.body(30.0),
            room,
            Align::Start,
            true,
        );
        let between = if role.words.is_empty() { 0.0 } else { 8.0 * u };
        let width = name.width.max(role.width);
        let height = pad_top + name.height + between + role.height + pad_bottom;
        let bottom = kit.height * if kit.portrait() { 0.78 } else { 0.86 };
        let plate = Rect::new(
            left,
            bottom - height,
            left + pad_left + width + pad_right,
            bottom,
        );
        let bar = Rect::new(
            left + inset,
            plate.y0 + inset,
            left + inset + bar_w,
            plate.y1 - inset,
        );
        let name_at = Point::new(left + pad_left, plate.y0 + pad_top);
        let role_at = Point::new(left + pad_left, name_at.y + name.height + between);
        Lower {
            kit,
            name,
            role,
            plate,
            bar,
            name_at,
            role_at,
        }
    }

    pub fn draw(&self, t: f64) -> Vec<Item> {
        let kit = &self.kit;
        let u = kit.u;
        let mut items = vec![kit.group(t, self.plate.center(), Vec2::new(8.0 * u, 0.0), 0.0)];
        let wipe = kit.enter(t, 0.0, 0.6).clamp(0.0, 1.0);
        if wipe > 0.0 {
            let mut shown = self.plate;
            shown.x1 = shown.x0 + self.plate.width() * wipe;
            // The shadow reaches below the plate: the wipe's clip does too.
            let mut clip = shown;
            clip.y1 += 60.0 * u;
            clip.x0 -= 60.0 * u;
            items.push(Item::Clip(clip));
            kit.plate(&mut items, self.plate, 1.0);
            items.push(Item::Pop);
        }
        let grown = kit.enter(t, 0.1, 0.55).clamp(0.0, 1.0);
        if grown > 0.0 {
            let mut bar = self.bar;
            bar.y0 = bar.y1 - self.bar.height() * grown;
            items.push(Item::Plate {
                rect: bar,
                radius: bar.width() / 2.0,
                color: kit.look.accent,
            });
        }
        let surface = Some(kit.look.surface);
        Reveal {
            block: &self.name,
            origin: self.name_at,
            color: kit.look.ink,
            backing: surface,
        }
        .masked(&mut items, |i| kit.enter(t, 0.18 + 0.05 * i as f64, 0.5));
        Reveal {
            block: &self.role,
            origin: self.role_at,
            color: kit.look.ink.fade(0.82),
            backing: surface,
        }
        .masked(&mut items, |i| kit.enter(t, 0.3 + 0.03 * i as f64, 0.5));
        items.push(Item::Pop);
        items
    }
}
