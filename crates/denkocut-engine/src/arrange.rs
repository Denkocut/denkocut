// SPDX-License-Identifier: AGPL-3.0-only
//! A layout is written as ordinary transform values (crop, scale, position),
//! so nothing new goes in the format, every value can be changed by hand
//! afterwards, and Undo takes the whole layout back as one change.
//! Layouts are worked out for one target's frame, since a cell of a 16:9
//! frame is a different shape in 9:16.

use crate::faces::Face;
use crate::model::{Operation, TimeRange, TransformValues};
use crate::util::round3;

/// A rectangle as fractions of the frame: left, top, width, height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Picture {
    /// Its size as shown, in pixels.
    pub size: (u32, u32),
    /// Its main face, as fractions of the picture.
    pub face: Option<Face>,
    /// The main video in a fill render is cropped on its face (render.rs);
    /// placed pictures are cropped in their middle.
    pub framed_on_face: bool,
}

/// A box in pixels: left, top, width, height.
type Area = (f64, f64, f64, f64);

/// In pixels of the frame-sized image a transform works on. The scaled
/// picture may run past the frame when filling.
fn placed_in_frame(p: &Picture, (w, h): (f64, f64), fit: &str) -> (Area, Option<(f64, f64)>) {
    let (pw, ph) = (p.size.0 as f64, p.size.1 as f64);
    let k = if fit == "fill" {
        (w / pw).max(h / ph)
    } else {
        (w / pw).min(h / ph)
    };
    let (sw, sh) = (pw * k, ph * k);
    let centre = p.face.map(|f| f.centre());
    let (left, top) = match (fit, centre, p.framed_on_face) {
        ("fill", Some((cx, cy)), true) => (
            -(cx * sw - w / 2.0).clamp(0.0, (sw - w).max(0.0)),
            -(cy * sh - h * 0.4).clamp(0.0, (sh - h).max(0.0)),
        ),
        _ => ((w - sw) / 2.0, (h - sh) / 2.0),
    };
    let face = centre.map(|(cx, cy)| (left + cx * sw, top + cy * sh));
    ((left, top, sw, sh), face)
}

/// Crops a window with the cell's shape, as large as fits, around the face,
/// else the middle.
pub fn fill_cell(p: &Picture, cell: Rect, (w, h): (u32, u32), fit: &str) -> TransformValues {
    let (fw, fh) = (w as f64, h as f64);
    let ((left, top, sw, sh), face) = placed_in_frame(p, (fw, fh), fit);
    let (x0, x1) = (left.max(0.0), (left + sw).min(fw));
    let (y0, y1) = (top.max(0.0), (top + sh).min(fh));
    let aspect = (cell.w * fw) / (cell.h * fh);
    let ww = (x1 - x0).min((y1 - y0) * aspect);
    let wh = ww / aspect;
    let (cx, cy) = face.unwrap_or(((x0 + x1) / 2.0, (y0 + y1) / 2.0));
    // Never more than half the picture cropped from one side (the limit the
    // transform keeps to).
    let place = |c: f64, size: f64, lo: f64, hi: f64, full: f64| {
        let start = (c - size / 2.0).clamp(lo, hi - size);
        start.clamp(
            (full - size - full / 2.0).max(lo),
            (full / 2.0).min(hi - size),
        )
    };
    let wx0 = place(cx, ww, x0, x1, fw);
    let wy0 = place(cy, wh, y0, y1, fh);
    let s = cell.w * fw / ww;
    let (mx, my) = ((wx0 + ww / 2.0) / fw, (wy0 + wh / 2.0) / fh);
    let (tx, ty) = (cell.x + cell.w / 2.0, cell.y + cell.h / 2.0);
    let pct = |v: f64| round3((v * 100.0).max(0.0));
    TransformValues {
        x: Some(round3((tx - (0.5 + (mx - 0.5) * s)) * 100.0)),
        y: Some(round3((ty - (0.5 + (my - 0.5) * s)) * 100.0)),
        scale: Some(round3(s * 100.0)),
        crop_left: Some(pct(wx0 / fw)),
        crop_right: Some(pct((fw - wx0 - ww) / fw)),
        crop_top: Some(pct(wy0 / fh)),
        crop_bottom: Some(pct((fh - wy0 - wh) / fh)),
        ..TransformValues::default()
    }
}

/// Width over height, in pixels, of the part inside the frame.
pub fn content_aspect(p: &Picture, (w, h): (u32, u32), fit: &str) -> f64 {
    let (fw, fh) = (w as f64, h as f64);
    let ((left, top, sw, sh), _) = placed_in_frame(p, (fw, fh), fit);
    let cw = (left + sw).min(fw) - left.max(0.0);
    let ch = (top + sh).min(fh) - top.max(0.0);
    cw / ch
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// `face` in fractions of the frame. Top right without one, clear of
/// captions at the bottom.
pub fn corner_away_from(face: Option<(f64, f64)>) -> Corner {
    let Some((fx, fy)) = face else {
        return Corner::TopRight;
    };
    let corners = [
        (Corner::TopRight, 1.0, 0.0),
        (Corner::TopLeft, 0.0, 0.0),
        (Corner::BottomRight, 1.0, 1.0),
        (Corner::BottomLeft, 0.0, 1.0),
    ];
    corners
        .iter()
        .max_by(|a, b| {
            let d = |c: &(Corner, f64, f64)| (c.1 - fx).powi(2) + (c.2 - fy).powi(2);
            d(a).total_cmp(&d(b))
        })
        .map_or(Corner::TopRight, |c| c.0)
}

/// `size` is a fraction of the frame's width (0.15 to 0.6).
pub fn pip_cell(corner: Corner, size: f64, aspect: f64, (w, h): (u32, u32)) -> Rect {
    let (fw, fh) = (w as f64, h as f64);
    let margin = 0.04 * fw.min(fh);
    let mut cw = size * fw;
    let mut ch = cw / aspect;
    if ch > 0.6 * fh {
        ch = 0.6 * fh;
        cw = ch * aspect;
    }
    let left = matches!(corner, Corner::TopLeft | Corner::BottomLeft);
    let top = matches!(corner, Corner::TopLeft | Corner::TopRight);
    let x = if left { margin } else { fw - margin - cw };
    let y = if top { margin } else { fh - margin - ch };
    Rect {
        x: x / fw,
        y: y / fh,
        w: cw / fw,
        h: ch / fh,
    }
}

pub fn cells(n: usize, (w, h): (u32, u32)) -> Vec<Rect> {
    if n == 4 {
        return [(0.0, 0.0), (0.5, 0.0), (0.0, 0.5), (0.5, 0.5)]
            .iter()
            .map(|(x, y)| Rect {
                x: *x,
                y: *y,
                w: 0.5,
                h: 0.5,
            })
            .collect();
    }
    let k = n.max(1) as f64;
    (0..n)
        .map(|i| {
            let at = i as f64 / k;
            if w >= h {
                Rect {
                    x: at,
                    y: 0.0,
                    w: 1.0 / k,
                    h: 1.0,
                }
            } else {
                Rect {
                    x: 0.0,
                    y: at,
                    w: 1.0,
                    h: 1.0 / k,
                }
            }
        })
        .collect()
}

/// Takes away the other transform values and keyframes first; no values
/// puts it back to as shot.
pub fn set(
    range: Option<TimeRange>,
    item: Option<String>,
    values: Option<TransformValues>,
) -> Operation {
    Operation::SetTransform {
        range,
        item,
        values: Box::new(values.unwrap_or_default()),
        key_at: None,
        key_offset: None,
        remove_key: false,
        only: Vec::new(),
        reset: true,
        clear_keys: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(face: Option<Face>) -> Picture {
        Picture {
            size: (1920, 1080),
            face,
            framed_on_face: false,
        }
    }

    fn face_at(x: f64) -> Face {
        Face {
            x: x - 0.05,
            y: 0.3,
            w: 0.1,
            h: 0.2,
            score: 0.9,
        }
    }

    #[test]
    fn a_half_of_a_split_screen_is_the_middle_half_of_the_picture() {
        let v = fill_cell(
            &wide(None),
            Rect {
                x: 0.0,
                y: 0.0,
                w: 0.5,
                h: 1.0,
            },
            (1920, 1080),
            "fit",
        );
        assert_eq!((v.crop_left, v.crop_right), (Some(25.0), Some(25.0)));
        assert_eq!((v.scale, v.x, v.y), (Some(100.0), Some(-25.0), Some(0.0)));
    }

    #[test]
    fn a_face_off_to_one_side_stays_in_its_half() {
        let v = fill_cell(
            &wide(Some(face_at(0.2))),
            Rect {
                x: 0.5,
                y: 0.0,
                w: 0.5,
                h: 1.0,
            },
            (1920, 1080),
            "fit",
        );
        // The window starts at the left edge: the face at 0.2 is inside it.
        assert_eq!((v.crop_left, v.crop_right), (Some(0.0), Some(50.0)));
        assert_eq!(v.x, Some(50.0));
    }

    #[test]
    fn picture_in_picture_keeps_the_whole_picture_in_a_corner() {
        let p = wide(None);
        let aspect = content_aspect(&p, (1920, 1080), "fit");
        let cell = pip_cell(Corner::BottomRight, 0.3, aspect, (1920, 1080));
        let v = fill_cell(&p, cell, (1920, 1080), "fit");
        assert_eq!(v.scale, Some(30.0));
        assert_eq!(v.crop_left, Some(0.0));
        assert!((cell.x + cell.w - (1.0 - 0.04 * 1080.0 / 1920.0)).abs() < 1e-9);
        assert_eq!(corner_away_from(Some((0.2, 0.3))), Corner::BottomRight);
        assert_eq!(corner_away_from(None), Corner::TopRight);
    }

    #[test]
    fn cells_run_across_a_wide_frame_and_down_a_tall_one() {
        assert_eq!(
            cells(2, (1920, 1080))[1],
            Rect {
                x: 0.5,
                y: 0.0,
                w: 0.5,
                h: 1.0
            }
        );
        assert_eq!(
            cells(2, (1080, 1920))[1],
            Rect {
                x: 0.0,
                y: 0.5,
                w: 1.0,
                h: 0.5
            }
        );
        assert_eq!(cells(4, (1920, 1080)).len(), 4);
    }
}
