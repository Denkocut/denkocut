// SPDX-License-Identifier: AGPL-3.0-only
//! Every value is a pure function of the time inside the graphic: no clock
//! and no randomness, so frame N always looks the same.

/// A CSS-style cubic Bézier easing curve: progress 0..1 to 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ease {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl Ease {
    /// The x values are clamped to 0..1, as CSS requires.
    pub fn new([x1, y1, x2, y2]: [f64; 4]) -> Ease {
        Ease {
            x1: x1.clamp(0.0, 1.0),
            y1,
            x2: x2.clamp(0.0, 1.0),
            y2,
        }
    }

    /// Exits: starts slowly and speeds away.
    pub const IN: Ease = Ease {
        x1: 0.55,
        y1: 0.0,
        x2: 1.0,
        y2: 0.45,
    };

    /// Counting numbers: a long, soft landing on the final value.
    pub const LAND: Ease = Ease {
        x1: 0.16,
        y1: 1.0,
        x2: 0.3,
        y2: 1.0,
    };

    pub fn at(&self, p: f64) -> f64 {
        if p <= 0.0 {
            return 0.0;
        }
        if p >= 1.0 {
            return 1.0;
        }
        let (cx, cy) = (3.0 * self.x1, 3.0 * self.y1);
        let (bx, by) = (
            3.0 * (self.x2 - self.x1) - cx,
            3.0 * (self.y2 - self.y1) - cy,
        );
        let (ax, ay) = (1.0 - cx - bx, 1.0 - cy - by);
        let x = |s: f64| ((ax * s + bx) * s + cx) * s;
        let y = |s: f64| ((ay * s + by) * s + cy) * s;
        let dx = |s: f64| (3.0 * ax * s + 2.0 * bx) * s + cx;
        // Newton's method, then bisection if it doesn't settle.
        let mut s = p;
        for _ in 0..8 {
            let err = x(s) - p;
            if err.abs() < 1e-7 {
                return y(s);
            }
            let d = dx(s);
            if d.abs() < 1e-7 {
                break;
            }
            s -= err / d;
        }
        let (mut lo, mut hi) = (0.0, 1.0);
        s = p;
        for _ in 0..40 {
            let v = x(s);
            if (v - p).abs() < 1e-7 {
                break;
            }
            if v < p {
                lo = s;
            } else {
                hi = s;
            }
            s = (lo + hi) / 2.0;
        }
        y(s)
    }
}

pub fn progress(t: f64, start: f64, length: f64) -> f64 {
    if length <= 0.0 {
        return if t >= start { 1.0 } else { 0.0 };
    }
    ((t - start) / length).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_runs_from_zero_to_one_and_matches_css() {
        let out = Ease::new([0.2, 0.0, 0.0, 1.0]);
        assert_eq!(out.at(0.0), 0.0);
        assert_eq!(out.at(1.0), 1.0);
        let linear = Ease::new([0.0, 0.0, 1.0, 1.0]);
        assert!((linear.at(0.37) - 0.37).abs() < 1e-6);
        // CSS ease-out (0, 0, 0.58, 1) at half way is about 0.6847.
        let ease_out = Ease::new([0.0, 0.0, 0.58, 1.0]);
        assert!(
            (ease_out.at(0.5) - 0.6847).abs() < 1e-3,
            "{}",
            ease_out.at(0.5)
        );
        assert!(out.at(0.5) > 0.5);
        assert!(Ease::IN.at(0.5) < 0.5);
    }
}
