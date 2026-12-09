// SPDX-License-Identifier: AGPL-3.0-only
//! The accent sits opposite the video's colour cast, so it stands out from
//! the picture; footage with no cast gets amber, the highlighter's colour.
//!
//! Colours are measured on the vectorscope's plane (scopes.rs): U towards
//! blue, V towards red, on gamma-encoded RGB.

use denkocut_motion::Color;

use crate::error::{not_found, Result};
use crate::model::Edit;
use crate::project::Project;
use crate::render;
use crate::scopes::{self, hue};
use crate::tools::Tools;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub ink: Color,
    pub accent: Color,
    pub surface: Color,
}

/// Accents that read on a dark surface (7:1 or more), around the wheel.
const ACCENTS: [Color; 8] = [
    Color::rgba(0xf0, 0xa6, 0x45, 0xff), // amber, the highlighter's
    Color::rgba(0xff, 0x8a, 0x66, 0xff), // coral
    Color::rgba(0xff, 0x7a, 0xb3, 0xff), // pink
    Color::rgba(0xb5, 0x9c, 0xff, 0xff), // violet
    Color::rgba(0x72, 0xa6, 0xff, 0xff), // blue
    Color::rgba(0x45, 0xd1, 0xe3, 0xff), // cyan
    Color::rgba(0x5f, 0xde, 0xa6, 0xff), // mint
    Color::rgba(0xbf, 0xe0, 0x5f, 0xff), // lime
];

/// Footage whose colours average out closer to grey than this has no cast.
/// Real talking-head footage measures 0.01 to 0.05.
const CAST: f64 = 0.012;

pub fn of_video(tools: &Tools, p: &Project, edit: &Edit) -> Result<Palette> {
    let segs = render::segments(p, edit);
    let duration = segs.last().map_or(0.0, |s| s.out_end);
    let shots: Vec<_> = [0.25, 0.5, 0.75]
        .iter()
        .filter_map(|f| scopes::shot_at(p, edit, duration * f, true).ok())
        .collect();
    if shots.is_empty() {
        return Err(not_found(
            "the main video has no picture to take colours from",
        ));
    }
    Ok(of_pixels(&scopes::sample_shots(tools, &shots)?))
}

/// Packed 8-bit RGB.
pub(crate) fn of_pixels(rgb: &[u8]) -> Palette {
    let mut px: Vec<(f64, (f64, f64))> = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[r, g, b]| {
            let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
            (0.299 * r + 0.587 * g + 0.114 * b, uv(r, g, b))
        })
        .collect();
    let mean = |px: &[(f64, (f64, f64))]| {
        let n = px.len().max(1) as f64;
        let (u, v) = px
            .iter()
            .fold((0.0, 0.0), |(a, b), (_, (u, v))| (a + u, b + v));
        (u / n, v / n)
    };
    let cast = mean(&px);
    px.sort_by(|a, b| a.0.total_cmp(&b.0));
    let shadows = mean(&px[..px.len().div_ceil(4)]);
    let accent = if cast.0.hypot(cast.1) < CAST {
        ACCENTS[0]
    } else {
        let opposite = (hue(cast.0, cast.1) + 180.0) % 360.0;
        let away = |c: &Color| {
            let (u, v) = uv(c.r as f64 / 255.0, c.g as f64 / 255.0, c.b as f64 / 255.0);
            let d = (hue(u, v) - opposite).abs();
            d.min(360.0 - d)
        };
        ACCENTS
            .into_iter()
            .min_by(|a, b| away(a).total_cmp(&away(b)))
            .unwrap_or(ACCENTS[0])
    };
    Palette {
        ink: from_yuv(0.95, at_most(shadows, 0.006), 0xff),
        accent,
        surface: from_yuv(0.085, at_most(shadows, 0.025), 0xdc),
    }
}

fn at_most((u, v): (f64, f64), len: f64) -> (f64, f64) {
    let l = u.hypot(v);
    if l > len {
        (u * len / l, v * len / l)
    } else {
        (u, v)
    }
}

/// Rec. 601; RGB in 0..1.
fn uv(r: f64, g: f64, b: f64) -> (f64, f64) {
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    (0.492 * (b - y), 0.877 * (r - y))
}

/// `y` in 0..1; the inverse of `uv`.
fn from_yuv(y: f64, (u, v): (f64, f64), alpha: u8) -> Color {
    let b = y + u / 0.492;
    let r = y + v / 0.877;
    let g = (y - 0.299 * r - 0.114 * b) / 0.587;
    let byte = |c: f64| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::rgba(byte(r), byte(g), byte(b), alpha)
}
