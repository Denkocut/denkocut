// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::Arc;

use vello_cpu::kurbo::{Affine, BezPath, Circle, Point, Shape, Vec2};

use super::Kit;
use crate::draw::Item;
use crate::icons::ICONS;
use crate::Error;

/// Its shapes are on a 256-unit square.
#[derive(Clone)]
pub(crate) struct Icon {
    tint: Arc<BezPath>,
    outline: Arc<BezPath>,
}

pub fn icon_names() -> impl Iterator<Item = &'static str> {
    ICONS.iter().map(|i| i.name)
}

pub(crate) fn icon(name: &str) -> Result<Icon, Error> {
    let name = name.trim();
    let found = ICONS
        .iter()
        .find(|i| i.name == name)
        .ok_or_else(|| Error::Invalid(format!("there's no icon called \"{name}\"")))?;
    let parse = |d: &str| {
        BezPath::from_svg(d)
            .map(Arc::new)
            .map_err(|e| Error::Invalid(format!("the icon {name} can't be read: {e}")))
    };
    Ok(Icon {
        tint: parse(found.tint)?,
        outline: parse(found.outline)?,
    })
}

/// One name given: the same icon for each of the `n` things.
pub(crate) fn icons(names: &[String], n: usize) -> Result<Vec<Option<Icon>>, Error> {
    let names: Vec<&String> = names.iter().filter(|x| !x.trim().is_empty()).collect();
    match names.len() {
        0 => Ok(vec![None; n]),
        1 => Ok(vec![Some(icon(names[0])?); n]),
        k if k == n => names.iter().map(|x| icon(x).map(Some)).collect(),
        k => Err(Error::Invalid(format!(
            "{k} icons for {n} parts: give one icon for each, or one for all"
        ))),
    }
}

impl Kit {
    /// `p` from 0 to 1: it fades up and settles from a little smaller.
    pub fn icon(
        &self,
        items: &mut Vec<Item>,
        icon: &Icon,
        centre: Point,
        size: f64,
        p: f64,
        answer: bool,
    ) {
        if p <= 0.0 {
            return;
        }
        let fade = p.min(1.0);
        let grow = 0.86 + 0.14 * p;
        items.push(Item::Group {
            transform: Affine::scale_about(grow, centre),
            opacity: fade,
        });
        let disc = Circle::new(centre, size * 0.62).to_path(0.1);
        items.push(Item::Shape {
            path: Arc::new(disc),
            transform: Affine::IDENTITY,
            color: self.look.accent.fade(0.14),
        });
        let glyph = size * 0.76;
        let at = Affine::translate(centre.to_vec2() - Vec2::new(glyph, glyph) / 2.0)
            * Affine::scale(glyph / 256.0);
        items.push(Item::Shape {
            path: icon.tint.clone(),
            transform: at,
            color: self.look.accent.fade(0.55),
        });
        let line = if answer {
            self.look.accent
        } else {
            self.look.ink
        };
        items.push(Item::Shape {
            path: icon.outline.clone(),
            transform: at,
            color: line,
        });
        items.push(Item::Pop);
    }

    /// At `p` its shaft reaches `p` of the way, with its head at the tip.
    pub fn arrow(
        &self,
        items: &mut Vec<Item>,
        from: Point,
        to: Point,
        p: f64,
        color: crate::Color,
    ) {
        let p = p.clamp(0.0, 1.0);
        let along = to - from;
        let length = along.hypot();
        if p <= 0.0 || length < 1.0 {
            return;
        }
        let dir = along / length;
        let side = Vec2::new(-dir.y, dir.x);
        let u = self.u;
        let (thick, head_l, head_w) = (5.0 * u, 20.0 * u, 13.0 * u);
        let tip = from + along * p;
        // The shaft stops under the head, which keeps its size as it comes.
        let base = tip - dir * head_l.min(length * p);
        let mut shaft = BezPath::new();
        let half = side * (thick / 2.0);
        if (base - from).hypot() > 0.0 && (base - from).dot(dir) > 0.0 {
            shaft.move_to(from + half);
            shaft.line_to(base + half);
            shaft.line_to(base - half);
            shaft.line_to(from - half);
            shaft.close_path();
            items.push(Item::Shape {
                path: Arc::new(shaft),
                transform: Affine::IDENTITY,
                color,
            });
            let cap = Circle::new(from, thick / 2.0).to_path(0.1);
            items.push(Item::Shape {
                path: Arc::new(cap),
                transform: Affine::IDENTITY,
                color,
            });
        }
        let mut head = BezPath::new();
        head.move_to(tip);
        head.line_to(base + side * head_w);
        head.line_to(base - side * head_w);
        head.close_path();
        items.push(Item::Shape {
            path: Arc::new(head),
            transform: Affine::IDENTITY,
            color: color.fade((p * 3.0).min(1.0)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_reads_and_fits_its_square() {
        for name in icon_names() {
            let i = icon(name).unwrap();
            for path in [&i.tint, &i.outline] {
                let b = path.bounding_box();
                assert!(
                    b.x0 >= -1.0
                        && b.y0 >= -1.0
                        && b.x1 <= 257.0
                        && b.y1 <= 257.0
                        && b.area() > 100.0,
                    "{name}: {b:?}"
                );
            }
        }
        assert!(icon("person").is_err());
    }

    #[test]
    fn one_icon_serves_every_part_and_a_wrong_count_is_refused() {
        let one = vec!["database".to_string()];
        assert_eq!(icons(&one, 3).unwrap().len(), 3);
        assert!(icons(&[], 3).unwrap().iter().all(Option::is_none));
        let two = vec!["database".to_string(), "cloud".to_string()];
        assert!(icons(&two, 3).is_err());
    }
}
