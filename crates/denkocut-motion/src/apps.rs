//! What TikTok, Reels and Shorts cover between them, as fractions of the
//! frame: above `TOP`, below `BOTTOM`, right of `RAIL` from `RAIL_TOP` down.

pub const TOP: f64 = 0.13;
pub const BOTTOM: f64 = 0.81;
pub const RAIL: f64 = 0.85;
pub const RAIL_TOP: f64 = 0.5;

/// Other shapes play with the app's parts beside them, not over them.
pub fn cover(width: f64, height: f64) -> bool {
    height >= width * 1.6
}
