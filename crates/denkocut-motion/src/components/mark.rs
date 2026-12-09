// SPDX-License-Identifier: AGPL-3.0-only
//! The bar holds still on the box and fades as it leaves: it never moves off
//! what it marks.

use vello_cpu::kurbo::Rect;

use super::Kit;
use crate::draw::Item;

/// How strong the bar is: the picture shows through it, as through a pen's ink.
const INK: f64 = 0.42;

pub(crate) struct Mark {
    kit: Kit,
    pub(super) plate: Rect,
}

impl Mark {
    /// `area`: x, y, width and height as fractions of the frame.
    pub fn new(kit: Kit, [x, y, w, h]: [f64; 4]) -> Mark {
        let x0 = x.clamp(0.0, 1.0) * kit.width;
        let y0 = y.clamp(0.0, 1.0) * kit.height;
        let plate = Rect::new(
            x0,
            y0,
            x0 + w.clamp(0.0, 1.0) * kit.width,
            y0 + h.clamp(0.0, 1.0) * kit.height,
        );
        Mark { kit, plate }
    }

    pub fn draw(&self, t: f64) -> Vec<Item> {
        let kit = &self.kit;
        let swept = kit.enter(t, 0.4, 0.45).clamp(0.0, 1.0);
        if swept <= 0.0 || self.plate.width() <= 0.0 {
            return Vec::new();
        }
        let r = self.plate;
        vec![Item::Plate {
            rect: Rect::new(r.x0, r.y0, r.x0 + r.width() * swept, r.y1),
            radius: (kit.look.radius * kit.u * 0.5).min(r.height() * 0.25),
            color: kit.look.accent.fade(INK * (1.0 - kit.exit(t))),
        }]
    }
}
